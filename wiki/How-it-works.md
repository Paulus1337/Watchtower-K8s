## Which apps are updated

Every tag is followed in the same way, such as `latest`, `stable`, `edge`, `main`, `16` or `1.27`. An image without a tag means `latest`. The controller keeps your tag and pull policy. Only when a single app or a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) goes back after a failed update can it add a digest behind your tag. The standard install needs no flag or annotation.

| App | What happens with a new image |
| --- | --- |
| Deployment or DaemonSet with `IfNotPresent` | See [the policy and fallback](#an-update-with-ifnotpresent). |
| Deployment or DaemonSet with `imagePullPolicy: Always` | Its pods are replaced, as after `kubectl rollout restart`, and every new pod pulls the tag. |
| StatefulSet | It is only reported, because many are databases that want a backup first. `watchtower-k8s/enable: "true"` has it updated as well, and `--statefulsets` on the controller does that for every StatefulSet, also for ones that are made later (new in 0.4). Make your backups before you set either: an image that was found more than a day ago is used in the next run. |
| DNS server (a container port 53) | With `IfNotPresent` it is updated like every other app with that policy, with `Always` it is only reported, see [DNS servers](#dns-servers). |
| An app without a health check, when you set `--require-probes` (new in 0.4) | It is only reported while one of its followed containers has neither a `readinessProbe` nor a `startupProbe`. Kubernetes holds a bad update back only when the app has told it how to see that a pod works. Add a probe, or say yes for that app with `watchtower-k8s/enable: "true"`. Init containers that end need none. |
| `imagePullPolicy: Never`, an image that you pinned by digest yourself, a workload that belongs to an operator | It is left alone. An app that is only reported anyway (a StatefulSet, a DNS server that is not updated, anything with monitor-only) is reported with `Never` as well, and `enable: "true"` then leaves it alone (`PullPolicy`). |
| Watchtower-K8s itself | The manifests of a release name its image with a digest, so it is left alone like every other image with a digest. With a moving tag in its own Deployment it updates itself like any other app: read first [what that costs](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-itself). |
| Jobs, CronJobs, single pods, standalone ReplicaSets, custom resources such as Argo Rollouts, ephemeral containers, image volumes | They are not followed. |

For a Deployment, the controller first matches the pod's labels and its ReplicaSet name, including the
`pod-template-hash`. It reads each ReplicaSet by name once per pod list in the same namespace. The pod's controller UID must
match the ReplicaSet UID, and the ReplicaSet's controller UID must match the Deployment UID. A failed read
or a UID mismatch stops the check with `pods not listed`. The controller never updates a ReplicaSet directly.
StatefulSet and DaemonSet pods have a direct controller reference to their workload.

When you create a workload without a pull policy, Kubernetes normally sets `Always` for `latest` and for an
untagged image without a digest. It sets `IfNotPresent` for other tags and digest-only references. Changing an
image later does not automatically change the pull policy.
[Which one suits an app](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#ifnotpresent-or-always)

All containers and init containers of an app are followed. [Annotations](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations) change this for one app, [environment variables](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables) for all apps.

### DNS servers

A node that uses a DNS server of the cluster cannot pull anything while that server restarts. So:

- With `IfNotPresent` it is updated like every other app with that policy, because the nodes pull the new image before the restart. When it is down, one node that has the image is enough after half of the time, so a node that is away does not hold the update up.
- With `Always` it is only reported. The same goes for `IfNotPresent` when there is no pull before the update (`--pull-first=false`, or the cluster refuses it).
- `watchtower-k8s/enable: "true"` has one with `Always` updated too. Do that only when the nodes can use another DNS server meanwhile.
- Set `watchtower-k8s/monitor-only: "true"` when it has the strategy `Recreate` and is not bound to its node: it may start on another one, which cannot pull the image then. Do the same in a cluster with the admission plugin `AlwaysPullImages`, where every pod asks the registry when it starts.

## How an update goes

1. **Look.** Once an hour by default, the controller lists workloads and checks the registry for each followed
   tag. It can download manifests and image metadata to identify the relevant digest without pulling image layers.
2. **Wait.** A new image gives the Event `UpdateAvailable` and waits for the cooldown of 24 hours, so that a publisher has time to withdraw a broken one. An app with [an update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) then waits for that window.
3. **Ask.** The controller submits the workload patch with the new digest as a dry run. With `--pull-first`,
   it can also try a pull container in one pod as a dry run. A recognized admission denial stops the update.
   A network failure delays it with `update not checked`. Other refusals can fall through to later checks. Enforce
   [signatures](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images)
   on actual writes and new pods too.
4. **Pull.** [Every node that the app may use](#the-pull) pulls the new image while the app keeps running. That needs Kubernetes 1.36 or newer, for an app with `Always` 1.35, and is new in 0.4; on an older cluster the nodes that run the app do. When it does not work within 30 minutes, nothing is restarted: you get `UpdateFailed`, and it is tried again after a day ([times and exceptions](#the-steps-in-detail)).
5. **Replace.** All new images of the app go out in one normal Kubernetes rollout, with the strategy and the probes of the app. So its containers wait for each other.
6. **Check.** `Updated` comes when the rollout is finished and at least as many pods as before have been ready for a minute. If that does not happen in 30 minutes, or when Kubernetes gives up earlier, you get `UpdateFailed`. With `IfNotPresent` every pod must also run the new image: otherwise you get `UpdateUnverified`, and for a pod that started another image the app is repaired once.

By default only one app is updated at a time (`--max-rollouts`).

### What starts the next check

A tag can move without any change in Kubernetes. Watchtower checks tags on the configured interval. Your CI job or a trusted [registry notification relay](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#registry-notifications) can also request a check as soon as a push succeeds.

During an update, Watchtower follows the workload and its pods through the Kubernetes API. A change to the observed generation, revision, replica count, pod readiness, running image or crash status can wake the controller. It reads the current objects again and checks the rollout rules. An accepted patch alone cannot prove success.

With several active apps, Watchtower takes turns starting from the resource versions returned by Kubernetes. Scheduled checks cover missed events and unavailable watches. Cooldowns, update windows, readiness time and failure deadlines still apply. The controller needs no Service or incoming webhook.

**When an update fails**, a Deployment or DaemonSet goes back by itself if a new pod crashes, cannot start or cannot pull its image. A `startupProbe` or `livenessProbe` can restart a container that hangs. A restart after the time limit counts as a crash while the pod is still not Ready. If it is Ready again, the controller gives it time to stay Ready. When an update includes a repair, the repaired container keeps its approved image.

New pods that run but are not Ready may be working on their data. The controller checks again on each scan. It goes back if one crashes, or if a pod is still not Ready a day after the update began. A pod created later gets a day from then. With `Recreate` it waits until the old pod has ended. A delayed rollback waits for a free place under `--max-rollouts` and checks the app again before it starts.

After `UpdateFailed`, you get `UpdateRolledBack` only when enough replacement pods have stayed Ready and their image IDs confirm the old images. When a node reports a platform image or a configuration ID, the controller checks it against the old digest at the registry. A mismatch, missing evidence, refusal or timeout gives `RollbackFailed`. The controller does not start a second rollback.

With `IfNotPresent` and the admission policy, the old digest goes in `watchtower-k8s/approved`. Otherwise it goes behind the tag. With `Always` the registry must still have the old image. If a manifest or GitOps tool removes the pin, the failed image can start again. The controller reports `PinLost`. The next new image goes out after its own cooldown.

StatefulSets need a separate [recovery opt-in](#statefulset-recovery) because Kubernetes can leave a broken pod in
place. The controller also leaves the app alone if it now belongs to an operator, has invalid settings or is only
reported. A one-time monitor-only update keeps its rollback protection for that rollout. When the old image is
known, the message includes [the command to go back](#going-back-to-the-old-version).

`WATCHTOWER_ROLLBACK=false` changes the default for Deployments, DaemonSets and groups. The annotation
`watchtower-k8s/rollback` decides for a single app. A [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups)
uses `watchtower-k8s/group-rollback` and goes back together. Turning rollback off globally also disables automatic
StatefulSet recovery. Kubernetes keeps the old pods as far as the update strategy allows. While fewer pods run
than before, other apps of the namespace wait for up to a day.

**What it remembers** is one annotation on each app, `watchtower-k8s/state`: digests, times and codes. So there is no database and no volume, waiting times and failed updates survive a restart, and the memory goes away together with the app. The pod template gets the time of the restart, `watchtower-k8s/restartedAt`, and with `IfNotPresent` on Kubernetes 1.36 and newer the exact image, `watchtower-k8s/approved`.

### StatefulSet recovery

Leave this off unless you have tested your backup and know the app can safely downgrade its data. A Ready replacement cannot prove data integrity. First allow ordinary updates. Set `WATCHTOWER_STATEFULSET_RECOVERY=evict` on the controller and `watchtower-k8s/statefulset-recovery: "evict"` on the StatefulSet metadata itself. Both are required. Setting either to `off`, disabling rollback globally or on the app, dry run and monitor-only mode prevent eviction. Update now does not authorize recovery.

Use OrderedReady, RollingUpdate, no partition, one unavailable pod at most and a readiness probe that checks the service. Start with all replicas healthy and one matching, current disruption budget. Use simple matchLabels selectors. Groups, operators, Parallel, OnDelete, init-only failures, pending pods, unhealthy siblings, unsupported selectors, missing evidence and a node that is not Ready require manual intervention.

The [optional example](https://github.com/Paulus1337/Watchtower-K8s/blob/main/deploy/rbac-statefulset-recovery.yaml) grants a separate namespaced Role. Replace the namespace, service account, selector, budget and pod name before applying. Use the highest ordinal, including any nonzero start. Check for an existing budget first. The default installation grants no eviction permission. Node health needs existing permission to list nodes. A namespaced install without this permission cannot recover a StatefulSet automatically.

Before rolling, the controller checks the old images, revision, owner, replicas, node and budget. If these checks fail, the guarded update stops. After the rollout timeout it can restore the recorded digests if the first updated pod repeatedly crashes. It tests the patch with the API server, waits for the restored generation and checks whether Kubernetes replaced the pod already. If the same pod is still blocking recovery, the controller records one attempt in the app state, checks the node and disruption budget, then reads the StatefulSet and pod again. If either changed, it stops. Otherwise it submits a single policy/v1 Eviction with the pod UID and resourceVersion. It never forces deletion or retries the eviction after a lost reply. Only a different UID, the restored revision and images, full availability and stable readiness confirm recovery. Check RollbackFailed and the logs if the recovery times out.

Between restarts the kubelet can briefly show `Terminated` instead of `CrashLoopBackOff`. If the new image has restarted at least twice and the container just exited with a nonzero code, the controller can check again up to twice. While running, it counts repeated reports of this exit at most once per minute for the same workload. It can act sooner if Kubernetes reports a confirmed crash and the other checks pass. It saves the count on the workload so a controller restart does not reset it. It repeats the checks and still requires `CrashLoopBackOff` before restoring the template. An exit code alone never authorizes a rollback or eviction. A local safety stop and a refusal from the API server have different messages. Check `RollbackFailed` events even when a one-time scan exits with code 0.

[Kubernetes](https://github.com/kubernetes/kubernetes/blob/v1.36.4/pkg/registry/core/pod/storage/eviction.go#L211-L281) can substitute its current resourceVersion on an unhealthy pod eviction. A pod can change between the last check and eviction. The UID still protects a replacement with the same name. See [forced rollback](https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#forced-rollback) and [API eviction](https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/).

### Update now

For a registry push, use `watchtower-k8s/check-now=true` to keep the cooldown, window, monitor-only setting and
rollback hold. See
[registry notifications](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#registry-notifications).

Reserve `watchtower-k8s/update-now` for a deliberate one-time operator override. Label the workload itself
(`metadata.labels`). Any value counts, even `false` or an empty string. Leave both request labels out of Git.

```sh
kubectl label -n shop deployment/web watchtower-k8s/update-now=true
```

After a successful scan the running controller watches for the label. If the watch fails, it can list requests every 30 seconds. A one-shot run checks it during the scan. On an app it follows and may update, it takes the label off and saves the request in `watchtower-k8s/state` in one patch before asking the registry. The request survives a restart. A dry run or a refused patch leaves the label in place. While running, the controller waits at least a minute before taking another request for the same app. Removing the label yourself after acceptance does not cancel the saved request.

The request skips the cooldown and update window once. For a
[group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups)
it applies to the whole group. It allows one update of a `monitor-only` app and one retry of an image the controller
rolled back. It leaves the monitor setting unchanged. A digest you pinned stays put. Disabled and excluded apps,
dry runs, StatefulSet opt-in, DNS and probe requirements, admission checks, pulls, rollout limits, health checks
and rollback rules still apply. See
[operator access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now).

### The pull

The default is to pull the new image before restarting the app. A pull can fail or miss a node.
[Pull rules and exceptions](#the-steps-in-detail) depend on the pull policy and the cluster's capabilities.

**On Kubernetes 1.36 and newer** the controller can use a temporary DaemonSet named `watchtower-pull-...` in its
own namespace to pull on eligible nodes, including those where the app does not run yet. This uses image volumes.
With `Always`, the same mechanism is available on Kubernetes 1.35.

- Its pods go where the app may go: they have the node selector, the node affinity and the tolerations of the app, and only run on nodes whose CPU the new image is made for. The node selector and the tolerations are read from a running pod of the app, so what your cluster adds to the pods of a namespace counts too; for a DaemonSet they are those of its template. Volumes are not looked at: an app that its volume binds to one node gets the image on every node that these rules allow.
- An app that asks for a device, with a resource such as `nvidia.com/gpu` or with a resource claim, gets no such DaemonSet, because Kubernetes would place its pods on nodes without the device too. Its nodes pull through pull containers, as described below.
- The new image is a read-only [image volume](https://kubernetes.io/docs/tasks/configure-pod-container/image-volumes/).
  The pod runs the controller image in wait mode without a service account token. The pull NetworkPolicy denies
  ingress and egress where enforced. The pod counts against the node's pod limit. A LimitRange can set resource
  requests. Quota or admission policies can block the pods. Check the log for `nodes without a pod`.
- When the nodes have the image, the update goes on and the DaemonSet is deleted. A node that does not get it in half of the time, for example because it is away, no longer holds the update up; the `Updating` message names it (`not pulled beforehand on ...`).
- Private images are pulled with the login of the node, or with the `imagePullSecrets` of the controller's own pod: see [private images on every node](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#private-images-on-every-node).
- The logins of the app are tried too (new in 0.4). The pods of this DaemonSet do not have the pull secrets of the app. So an app with `imagePullPolicy: Always` and `imagePullSecrets` of its own also gets a pull container in up to eight of its running pods. As a rule the node has the image by then, and the kubelet only asks the registry, with the logins that the new pod will use. When the controller's own pod has `imagePullSecrets`, every app gets such pull containers in its running pods: from Kubernetes 1.35 on, an image that was pulled with a login is not free for a pod with another login or with none. A login that is broken or that the registry refuses then ends the update before anything is restarted. With `--pull-first=false` nothing of this is asked.
- For an app with `IfNotPresent`, a node with Kubernetes 1.35 or 1.36 also asks the registry what the tag names about once a minute while the DaemonSet exists; from 1.37 on it asks once.
- Each node pulls the new image once through the DaemonSet. [Separate checks of repository access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#private-images-on-every-node) can add registry requests. With many nodes and a registry that limits pulls, such as Docker Hub without an account, give the nodes a login or a mirror.

Where that DaemonSet does not work, the controller uses pull containers in the running pods of the app, as version 0.3 did. That is so on Kubernetes before 1.35, with containerd before 2.1 or CRI-O before 1.31, and without the Role `watchtower-k8s-pull` of the manifest: the log says it once with `no pull on every node`. An app with `IfNotPresent` goes that way as well where [the admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) does not work. Then only nodes that run the app have the new image before the restart.

### An update with IfNotPresent

With `IfNotPresent` a node can reuse its cached image. A restart alone can start the old image again.

**On Kubernetes 1.36 and newer** the controller can write an approved digest into the
`watchtower-k8s/approved` annotation of the pod template. The
[admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy)
adds that digest to the matching container or init container in each new pod. The workload keeps the plain tag.
Check the new pod's image field to verify the digest. The policy uses `failurePolicy: Ignore`, so a policy
evaluation error can leave the pod with the plain tag.

- As long as the policy keeps applying the annotation, a pod created later gets the same digest on any node.
- Changing the tag breaks the match with the annotation. With `IfNotPresent` the pod can use a cached image
  under the new tag.
- The nodes also refresh the tag itself when they pull, so that it does not stay on an old image.
- A tool that replaces the whole object takes the annotation away, see [annotations belong in Git as well](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps#annotations-belong-in-git-as-well).

**Where the policy does not work**, the controller has every node of the app pull the tag first, as version 0.3 did. That is so on Kubernetes before 1.36, with the namespaced install until an admin adds the policy, and without the Role `watchtower-k8s-pull`. The log says it once with `no exact versions`. This is the order then:

1. **The image goes to every node, by its digest.** Every node that has pods of the app pulls the new image by its digest, through a pull container in one of those pods for each distinct list of pull secrets. Nothing changes for what runs: a pull by digest does not move the tag.
2. **Every node pulls the tag.** When all these nodes have the image, the registry is asked once more. If the tag still names that image, every node pulls the tag itself, through a second pull container. Nothing is downloaded again, but the tag on the node now names the new image. The controller compares the result with the pull by digest on that same node. If the digest pull shows a new arm64 image, an unchanged amd64 image in the same index cannot make the old arm64 image pass. When a node got another one, for example through a mirror that is behind, nothing is restarted and the app is held (`NodeTag`); it is tried again once a night, and after a week once a week.
3. **The restart.** One normal rollout, as with `Always`. The new pods start what their node has under the tag.
4. **Every pod is checked.** Every pod must run the new image. A pod that started another one is named in an `UpdateUnverified` message. That happens when it landed on a node that had no pod of the app before, so that node did not pull.
5. **One repair.** The controller then does steps 1 to 3 once more in its next run, with the nodes that have pods now; the `Updating` message of a repair starts with `repair:`. If a pod starts another image again after that, it is repaired at most once a week, until the next new image. When the registry does not know the image of a pod any more, so that nobody can say which one it is, one repair is tried right after the update; after that such a pod is left as it is.

From step 2 on the tag on the node is moved, also when no restart follows. A container that restarts by itself on that node, also in an old pod, starts the new image.

This way needs three things:

- the pull before the update, `--pull-first`, which is on by default;
- the right to add pull containers to pods (`patch` on `pods/ephemeralcontainers`), which the manifests give;
- nodes with containerd. `kubectl get nodes -o wide` shows the runtime.

The standard install on nodes with containerd has all three, so there is nothing to set. Without one of them the app is reported with `PullNeeded` and not updated. That is the case on nodes with CRI-O or the Docker runtime before Kubernetes 1.36. Apps with `Always` are updated everywhere. Read also [what this way cannot do](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#limits-with-ifnotpresent).

### The steps in detail

**Look**

- A full scan starts with a fresh list. A newly created app is included in the next full scan. Targeted
  checks can read individual workloads between scans.
- Many tags point to a list with one image per platform. Only the images for the platforms of your nodes count, so a change for another CPU updates nothing.

**Wait**

- The clock starts when the controller first sees the image, not at a date that the image claims.
- If the tag moves on meanwhile, the newer image starts its own wait. If the tag moves back, nothing happens.
- A tag that keeps moving holds an app up for at most three cooldowns, unless another container of the app still has to wait or something else stops the update. Time in which the controller did not run counts too: when an image was waiting before a stop of days, the one that the tag has afterwards can be used at once.
- One exception, only for an app that still has a digest of version 0.1 or 0.2 in its image field: when that image is gone from the registry, the app gets the image behind the tag at once when no pod has been ready for a minute, unless you went back from that image. When the tag has the same content under a new digest, one pod that cannot start is enough.

**Pull with the DaemonSet**

- The time for the pull is `--rollout-timeout`, at least 10 minutes. The update goes on as soon as every node has the image, and after half of the time (at least 5 minutes) without the nodes that do not have it.
- After half the pull time, pull containers can take over on nodes still missing the image. If a node reports a pull failure, success on another node cannot confirm the pull on the affected node. Watchtower waits for the app pull result there or the timeout while the app is healthy.
- Watchtower remembers slow nodes for up to a day. A successful pull clears the delay for that node. If the API server drops the image volumes, Watchtower suspends DaemonSet use for a day.
- The pods of the app on a node that did not get the image pull it through a pull container as well, for example because only the app has the login of a private registry.
- Kubernetes can garbage-collect the DaemonSet when its owner pod is deleted. Restarting only the controller
  process leaves that pod in place.
- A node that joins the cluster later has none of these images. It pulls when a pod of the app starts there.

**Pull with pull containers**

- The controller adds a short-lived [ephemeral container](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/) named `watchtower-pull-...` to a pod of the app. Its only purpose is that the node pulls an image; the program in it is never started, and it gets no rights, no volumes and no secrets. See [what it puts into your pods](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#what-it-puts-into-your-pods).
- With `Always` the first 8 ready pods of the app get one, for the new image by its digest. With `IfNotPresent` every node that has pods of the app gets them: first for the image by its digest, then for the tag.
- A node also gets the images of the other followed containers when the new pod needs one that it does not have.
- A pod takes at most 3 pull containers that are not finished.
- While a node pulls for a pull container, its kubelet does nothing else for that pod, and by default the other pulls of that node wait as well (`serializeImagePulls: false` in the configuration of the kubelet lets them run side by side).
- The kubelet has to keep at least one dead container per container, as it does by default: with `--maximum-dead-containers-per-container=0` it runs a pull container again about every two minutes.
- With `Always` an app is updated without that pull in three cases, unless it is a DNS server. No pod of it has been ready for a minute, so it has nothing to lose: it goes on after half of the time. Its nodes ignore the pull container, such as virtual nodes: after half of the time as well. Or the cluster refuses the pull container, because of a missing right, an admission policy, or an API server that has ephemeral containers switched off (possible from Kubernetes 1.38 on): at once, and the log says `pull refused`.
- With `IfNotPresent` nothing is updated without it where the admission policy does not work. After half of the time a node is left out when none of its pods of the app is ready, or when it ignores the pull container, and after the whole time every node that has not pulled the image. The update goes on with the other nodes, and a pod on a node that was left out is repaired afterwards. When no node is left, you get `UpdateFailed`. When the cluster refuses the pull container, or a node has another runtime than containerd, the app is reported with `PullNeeded`.
- The time for the pull is 30 minutes (`--rollout-timeout`, at least 10 minutes). With `IfNotPresent` an app with more than 15 pods gets 2 minutes per pod, at most 6 hours, and the pull of the tag may take as long again. A pull of a tag that is not done by then goes on by itself and brings what the tag names then: the `UpdateFailed` message names its pods, and deleting them ends further tries (before Kubernetes 1.38 a pull that runs at that moment is still finished first, and the pod stays in `Terminating` until then). When the controller did not run for a part of that time, the pull starts anew instead of failing. A pull that failed is tried again once a night; for an app with `IfNotPresent` once a week after the first week, because every try leaves a pull container in its pods until they are replaced.

**Replace**

- New pods get what the tag names at that moment: in the registry with `Always`, on their node with `IfNotPresent` where the admission policy does not work. So the controller asks the registry once more right before the restart, and with `IfNotPresent` also right before the nodes pull the tag: when the tag has moved on, nothing is replaced and the newer image starts its own wait. Without an answer the update waits.
- While the new image of one container cannot go out, the other containers of the app wait as well, because a restart starts all of them again. That is so when it cannot be read or pulled, has no variant for your nodes, or is held (`NodeTag`, `RolledBack`). Two exceptions, both for a container with `IfNotPresent`, which a restart starts again with the image that it had: one that is held with `PullNeeded`, and one whose registry cannot be read while no new image of it was waiting. They do not hold the others up.

**Check**

- With `Always` one pod that reports the new image is enough. With `IfNotPresent` every pod that reports an image of that repository has to run the new one. Otherwise you get `UpdateUnverified` with the names of those pods, and [one repair](#an-update-with-ifnotpresent).
- An app with more than 15 pods gets 2 minutes per pod instead of the 30 minutes, at most 6 hours. Twice `--rollout-timeout` after its restart (the setting counts as 10 minutes here when it is lower) it no longer counts for `--max-rollouts`, so that the others do not wait for it.
- When the controller starts in between, for example after a power cut, that time starts again. The update is still followed but no longer counted, so another app can start next to it.
- An app that was short of pods before, for example because a node is away, only has to be as good as before, with at least one ready pod. But Kubernetes itself may refuse to go on: a Deployment with `maxUnavailable: 0`, or a DaemonSet with `maxUnavailable: 1` and a node that is away, waits for the missing pod first, and the update ends as `UpdateFailed`. A higher `maxUnavailable` helps.

## Going back to the old version

When the message gives a rollback command, use the full digest shown there. For example, with `OLD_DIGEST`
set to the complete `sha256:...` digest for the `app` container in `deployment/web`, run

```sh
kubectl set image -n default deployment/web "app=ghcr.io/example/app:stable@${OLD_DIGEST:?set the previous digest}"
```

The command writes the old digest behind the tag. Kubernetes uses that digest with either pull policy.
A digest you write yourself normally gives `DigestPinned` for that container. Remove it to resume tag tracking.
Other containers in the workload can still be followed.

**To follow the tag again**, take the digest out, with the same command without `@sha256:...` or with your own manifest. Do that when the publisher has a newer image. The controller finds it in its next run and rolls it out after its cooldown. Until then a pod that starts anew gets the image that you went back from: with `Always` when the registry still has it under the tag, with `IfNotPresent` in any case. The annotation `watchtower-k8s/cooldown: "0"` on the app shortens that wait to the next run.

**The old digest** is also in the state annotation (`previous`), which the message names when the command would be too long, and, as `old`, in the `UpdateAvailable` line of the log. A node that no longer has the old image pulls it again, so going back works as long as the registry has that image.

**StatefulSets.** Before intervening, confirm the restored template, check whether
[automatic recovery](#statefulset-recovery) is active and verify that the data is safe to downgrade. With
`RollingUpdate` and `OrderedReady`, a broken pod can block further progress even after you restore the template.
Follow your application's recovery procedure for any pod that remains stuck.

**`kubectl rollout undo` brings the old image back for an app with `IfNotPresent`** when the earlier pod template has the annotation `watchtower-k8s/approved` too. So it does from the second update with [the admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) on (Kubernetes 1.36 and newer, new in 0.4). The controller then reports `RolledBack` and waits for the next new image.

**In all other cases `kubectl rollout undo`, your own manifest (`kubectl apply`) and `helm rollback` do not bring the old image back**, with either pull policy: the image field has the same tag as before. With `Always` every new pod pulls the new image again, and with `IfNotPresent` it starts the image of the annotation, or the new image that the node has under the tag. One exception: when a failed update of a Deployment has left its old pods running, `kubectl rollout undo` removes the new pods and keeps the old ones, until one of them is replaced or restarts. The controller then reports `RolledBack` and waits for the next new image, and the other containers of such an app wait as well.

**`kubectl rollout undo` of a Deployment also brings back its annotations** as they were with that earlier version, among them the settings of this controller: a setting that you changed since then is the old one again. A DaemonSet or a StatefulSet gets only its pod template back.

**A later `kubectl apply`, `helm upgrade` or GitOps sync** takes your digest out again, because your own manifest has the plain tag. The pods then start the image that you went back from. Write the old digest in your own manifest as well, until there is a newer image.

**Can a rolled-back image run again?** A digest you pinned keeps that container on the selected image.
After automatic rollback, `update-now` allows one deliberate retry. Removing a pin or an approval can start the failed
image again. After `kubectl rollout undo` the controller can lose track of earlier changes if it missed several
updates, restarted, ran with `--run-once` or followed more than 4,096 containers in the namespace.
