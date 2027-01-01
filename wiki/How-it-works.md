## Which apps are updated

Watchtower follows tags such as `latest`, `stable`, `edge`, `main`, `16` or `1.27`. An image without a tag means `latest`. Updates keep the tag and pull policy and append the selected digest to the image field. The controller remembers which pins it manages. A digest you supplied yourself stays in place.

![Watchtower-K8s 0.4.0-dev.2 checks tags, pins digests and watches Kubernetes rollouts.](https://raw.githubusercontent.com/Paulus1337/Watchtower-K8s/main/diagram.svg)

| App | What happens with a new image |
| --- | --- |
| Deployment or DaemonSet with `IfNotPresent` | New pods use the selected [image digest](#an-update-with-ifnotpresent). A cached copy of that digest can be reused. |
| Deployment or DaemonSet with `Always` | Kubernetes checks the registry when starting the container and uses the selected digest. Cached layers can still be reused. |
| StatefulSet | It is only reported, because many are databases that want a backup first. `watchtower-k8s/enable: "true"` has it updated as well, and `--statefulsets` on the controller does that for every StatefulSet, also for ones that are made later (new in 0.4). Make your backups before you set either: an image that was found more than a day ago is used in the next run. |
| DNS server (a container port 53) | Reported by default. See [DNS servers](#dns-servers) before opting in. |
| An app without a health check, when you set `--require-probes` (new in 0.4) | It is only reported while one of its followed containers has neither a `readinessProbe` nor a `startupProbe`. Kubernetes holds a bad update back only when the app has told it how to see that a pod works. Add a probe, or say yes for that app with `watchtower-k8s/enable: "true"`. Init containers that end need none. |
| `imagePullPolicy: Never`, an image that you pinned by digest yourself, a workload that belongs to an operator | It is left alone. An app that is only reported anyway (a StatefulSet, a DNS server that is not updated, anything with monitor-only) is reported with `Never` as well, and `enable: "true"` then leaves it alone (`PullPolicy`). |
| Watchtower-K8s itself | The manifests of a release name its image with a digest, so it is left alone like every other image with a digest. With a moving tag in its own Deployment it updates itself like any other app: read first [what that costs](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-itself). |
| CronJob | Off by default. [Enable CronJobs](#cronjobs) to manage images for future scheduled runs. |
| Jobs, single pods, standalone ReplicaSets, custom resources such as Argo Rollouts, ephemeral containers, image volumes | Watchtower leaves them unchanged. |

For a Deployment, the controller first matches the pod's labels and its ReplicaSet name, including the
`pod-template-hash`. It reads each ReplicaSet by name once per pod list in the same namespace. The pod's controller UID must
match the ReplicaSet UID, and the ReplicaSet's controller UID must match the Deployment UID. A failed read or a UID mismatch normally leaves the Deployment in degraded monitoring. See [ReplicaSet access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#replicaset-access) and [pods not listed](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#the-log-line-pods-not-listed). The controller never updates a ReplicaSet directly.
StatefulSet and DaemonSet pods have a direct controller reference to their workload.

When you create a workload without a pull policy, Kubernetes normally sets `Always` for `latest` and for an
untagged image without a digest. It sets `IfNotPresent` for other tags and digest-only references. Changing an
image later does not automatically change the pull policy.
[Which one suits an app](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#ifnotpresent-or-always)

All containers and init containers of an app are followed. [Annotations](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations) change this for one app, [environment variables](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables) for all apps.

### DNS servers

A node may need DNS to find its registry. If you restart its only DNS server, the replacement pod may be unable to pull its own image. This can happen with either pull policy. Watchtower reports these apps by default. Set `watchtower-k8s/enable: "true"` only if the nodes can resolve registry names while the server is down.

## CronJobs

Set `WATCHTOWER_CRONJOBS=true` or `--cronjobs` with the [separate Role and RoleBinding](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#optional-cronjob-access) in each watched namespace. Set `--namespaces` to match. Watchtower reads Job results and changes the CronJob template for future runs. It never creates, restarts or edits a Job, including a run already in progress.

1. **First pin.** Watchtower resolves the selected regular and init container tags. The initial pin respects the update window without waiting for cooldown. Images you pinned yourself and containers with `imagePullPolicy: Never` are left alone.
2. **Check platforms.** Watchtower checks the registry for the selected images on the required platforms. For private images, configure [registry access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries) for Watchtower and check the workload pull credentials separately. Watchtower uses no credentials from Job pods.
3. **Pin.** After a successful dry run, Watchtower writes the selected images as `tag@sha256:...` in `spec.jobTemplate.spec.template.spec`. It keeps your pull policies, including `Always`. The digest fixes the image for future runs even when the tag moves. A GitOps sync that removes the digest can bypass this protection.
4. **Confirm.** On subsequent scans Watchtower checks Jobs owned by this CronJob with the matching template marker and containers. The first matching Job to finish decides the outcome. A successful Job confirms the images. Keep successful and failed Job history long enough for a scan. A short cleanup deadline or zero history limit can leave confirmation pending.
5. **Later updates.** New digests wait for the cooldown and update window before the next template change. If the matching Job fails and automatic rollback is enabled, Watchtower restores the previous confirmed images for future runs. It reports failure when no successful baseline exists. Rollback cannot undo work already performed by a Job.

CronJobs use scheduled scans. Leave group annotations and the `check-now` and `update-now` labels off them. Suspended CronJobs wait until you resume them.

## How an update goes

Deployments, DaemonSets and StatefulSets use the rollout checks below. [CronJobs](#cronjobs) use Job results instead.

1. **Look.** Once an hour by default, the controller lists workloads and checks the registry for each followed
   tag. It can download manifests and image metadata to identify the relevant digest without pulling image layers.
2. **Wait.** A new image gives the Event `UpdateAvailable` and waits for the cooldown of 24 hours, so that a publisher has time to withdraw a broken one. An app with [an update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) then waits for that window.
3. **Check admission.** Watchtower sends the proposed patch for the actual workload to the API server as a dry run. Kubernetes still checks the real update and the pods it creates. Enforce [image signatures](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) at admission.
4. **Update the template.** Watchtower patches selected image fields in the regular and init containers and records the change. Every updated image gets its tag and digest together. Kubernetes runs the rollout using the workload strategy and probes.
5. **Observe.** Watchtower checks Kubernetes status, pod readiness and image IDs. It reports `Updated` after rollout confirmation, `UpdateUnverified` when image evidence is incomplete and `UpdateFailed` when the rollout fails. A successful patch alone cannot prove success.

By default only one app is updated at a time (`--max-rollouts`).

### What starts the next check

A tag can move without any change in Kubernetes. Watchtower checks tags on the configured interval. Your CI job or a trusted [registry notification relay](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#registry-notifications) can also request a check as soon as a push succeeds.

During an update, Watchtower follows the workload and its pods through the Kubernetes API. A change to the observed generation, revision, replica count, pod readiness, running image or crash status can wake the controller. It reads the current objects again and checks the rollout rules. An accepted patch alone cannot prove success.

With several active apps, Watchtower takes turns starting from the resource versions returned by Kubernetes. Scheduled checks cover missed events and unavailable watches. Cooldowns, update windows, readiness time and failure deadlines still apply. The controller needs no Service or incoming webhook.

**When an update fails**, a Deployment or DaemonSet goes back by itself if a new pod crashes, cannot start or cannot pull its image. A `startupProbe` or `livenessProbe` can restart a container that hangs. A restart after the time limit counts as a crash while the pod is still not Ready. If it is Ready again, the controller gives it time to stay Ready. When an update includes a repair, the repaired container keeps its approved image.

New pods that run but are not Ready may be working on their data. The controller checks again on each scan. It goes back if one crashes, or if a pod is still not Ready a day after the update began. A pod created later gets a day from then. With `Recreate` it waits until the old pod has ended. A delayed rollback waits for a free place under `--max-rollouts` and checks the app again before it starts.

After `UpdateFailed`, you get `UpdateRolledBack` only when enough replacement pods have stayed Ready and their image IDs confirm the old images. When a node reports a platform image or a configuration ID, the controller checks it against the old digest at the registry. A mismatch, missing evidence, refusal or timeout gives `RollbackFailed`. The controller does not start a second rollback.

Rollback writes the previous image digest into the template. Keep that digest available in the registry. A manifest or GitOps sync that removes the pin can reintroduce the failed image. A later candidate still has its own cooldown.

StatefulSets need a separate [recovery opt-in](#statefulset-recovery) because Kubernetes can leave a broken pod in
place. The controller also leaves the app alone if it now belongs to an operator, has invalid settings or is only
reported. A one-time monitor-only update keeps its rollback protection for that rollout. When the old image is
known, the message includes [the command to go back](#going-back-to-the-old-version).

`WATCHTOWER_ROLLBACK=false` changes the default for Deployments, DaemonSets and groups. The annotation
`watchtower-k8s/rollback` decides for a single app. A [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups)
uses `watchtower-k8s/group-rollback` and goes back together. Turning rollback off globally also disables automatic
StatefulSet recovery. Kubernetes keeps the old pods as far as the update strategy allows. While fewer pods run
than before, other apps of the namespace wait for up to a day.

**What it remembers.** The `watchtower-k8s/state` annotation stores digests, timestamps and status codes on the workload. Cooldowns and failed updates survive a restart without a database or persistent volume. The pod template records the restart time in `watchtower-k8s/restartedAt` and the selected digests in the image fields.

### StatefulSet recovery

Leave this off unless you have tested your backup and know the app can safely downgrade its data. A Ready replacement cannot prove data integrity. First allow ordinary updates. Set `WATCHTOWER_STATEFULSET_RECOVERY=evict` on the controller and `watchtower-k8s/statefulset-recovery: "evict"` on the StatefulSet metadata itself. Both are required. Setting either to `off`, disabling rollback globally or on the app, dry run and monitor-only mode prevent eviction. Update now does not authorize recovery.

Use OrderedReady, RollingUpdate, no partition, one unavailable pod at most and a readiness probe that checks the service. Start with all replicas healthy and one matching, current disruption budget. Use simple matchLabels selectors. Groups, operators, Parallel, OnDelete, init-only failures, pending pods, unhealthy siblings, unsupported selectors, missing evidence and a node that is not Ready require manual intervention.

The [optional example](https://github.com/Paulus1337/Watchtower-K8s/blob/main/deploy/rbac-statefulset-recovery.yaml) grants a separate namespaced Role. Replace the namespace, service account, selector, budget and pod name before applying. Use the highest ordinal, including any nonzero start. Check for an existing budget first. The default installation grants no eviction permission. Node health needs existing permission to list nodes. A namespaced install without this permission cannot recover a StatefulSet automatically.

Before rolling, the controller checks the old images, revision, owner, replicas, node and budget. If these checks fail, the guarded update stops. After the rollout timeout it can restore the recorded digests if the first updated pod repeatedly crashes. It tests the patch with the API server, waits for the restored generation and checks whether Kubernetes replaced the pod already. If the same pod is still blocking recovery, the controller asks Kubernetes whether it can create an eviction for that exact pod name. A denied or inconclusive review leaves the attempt unused. The next eligible check can retry while recovery is still within its deadline. After approval, the controller records one attempt in the app state, checks the node and disruption budget, then reads the StatefulSet and pod again. If either changed, it stops. Otherwise it submits a single policy/v1 Eviction with the pod UID and resourceVersion. It never forces deletion or retries the eviction after a lost reply. Only a different UID, the restored revision and images, full availability and stable readiness confirm recovery. Check RollbackFailed and the logs if the recovery times out.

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
dry runs, StatefulSet opt-in, DNS and probe requirements, admission checks, rollout limits, health checks
and rollback rules still apply. See
[operator access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now).

### The pull

In a mixed cluster the runtime can report an older image index on a node whose architecture did not change. Watchtower checks that the old and new indexes resolve to the same single image for that node's platform. Without a known node platform it cannot use this exception. Explicit `--platforms` skips node discovery and provides no per-node mapping.

Watchtower checks registry metadata from its single controller container. It never schedules a pull DaemonSet or helper pod and never injects ephemeral containers into existing pods. The node pulls the image for the actual workload when Kubernetes starts the container. A registry lookup and a successful admission preview cannot prove that the node can pull the image. Verify [workload pull credentials](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#private-images-on-every-node) in each target namespace.

### An update with IfNotPresent

Watchtower writes the selected digest directly into the workload template. For example, an update changes `nginx:stable` to `nginx:stable@sha256:...` using the full digest. Kubernetes uses that digest to identify the image. A stale copy of the moving tag cannot satisfy a different digest. This also applies to init containers.

The first update changes how the image field appears to [Helm and GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps). Keep the pin and state annotation together. A controller-managed pin lets Watchtower keep checking the original tag. The pull policy remains `IfNotPresent`.

On Kubernetes 1.36 or newer, the [compatibility policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) can still apply `watchtower-k8s/approved` records from older templates. New image pins work without that policy. Verify any legacy pins before removing the policy or its binding.

### The steps in detail

**Look**

- A full scan starts with a fresh list. A newly created app is included in the next full scan. Targeted
  checks can read individual workloads between scans.
- Many tags point to a list with one image per platform. Only the images for the platforms of your nodes count, so a change for another CPU updates nothing.

**Wait**

- The clock starts when the controller first sees the image, not at a date that the image claims.
- If the tag moves on meanwhile, the newer image starts its own wait. If the tag moves back, nothing happens.
- A tag that keeps moving holds an app up for at most three cooldowns, unless another container of the app still has to wait or something else stops the update. Time in which the controller did not run counts too: when an image was waiting before a stop of days, the one that the tag has afterwards can be used at once.

**Replace**

- Watchtower checks the selected digest before changing the template. A moving tag cannot change the image selected by the pin.
- Container changes in one template roll out together. An unpinned container excluded from tracking can still get a different image on restart.

**Check**

- Watchtower compares reported image IDs with the selected digest and its platform images. Missing or inconsistent evidence can leave the rollout unverified. Check the actual pods and image fields before intervening.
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

**To follow the tag again**, remove a user pin only when the image behind the tag is safe to run. This template change can start a rollout immediately. A pod with `IfNotPresent` can then reuse a cached image for the plain tag.

**The old digest** is also in the state annotation (`previous`), which the message names when the command would be too long, and, as `old`, in the `UpdateAvailable` line of the log. A node that no longer has the old image pulls it again, so going back works as long as the registry has that image.

**StatefulSets.** Before intervening, confirm the restored template, check whether
[automatic recovery](#statefulset-recovery) is active and verify that the data is safe to downgrade. With
`RollingUpdate` and `OrderedReady`, a broken pod can block further progress even after you restore the template.
Follow your application's recovery procedure for any pod that remains stuck.

**Check the previous revision before `kubectl rollout undo`.** A template with the old digest can restore that image. A moving tag alone cannot guarantee the previous content. On an older template, a matching `watchtower-k8s/approved` record needs its admission policy. The same distinction applies to `kubectl apply` and `helm rollback`.

**`kubectl rollout undo` of a Deployment also brings back its annotations** as they were with that earlier version, among them the settings of this controller: a setting that you changed since then is the old one again. A DaemonSet or a StatefulSet gets only its pod template back.

**Restoring an older Deployment revision.** Watchtower checks the revision history of the ReplicaSet that owns the Pods. If Kubernetes reuses an older ReplicaSet and restores a completed managed pin, a fresh controller can recognize the rollback even if the Deployment annotations no longer show the intervening rollout. It records the restored revision once. If the tag points to different content and the controller lacks a newer observation, it holds that digest as `RolledBack`. A later new digest can still update the app. This check needs verified ownership and ReplicaSet history. It cannot infer a rollback from the tag alone.

**Review GitOps and Helm reconciliation.** If the desired manifest still holds a plain tag, a later sync can remove a pin. Preserve the digest in your source of truth when an exact image must remain in use.

**Can a rolled-back image run again?** A digest you pinned keeps that container on the selected image.
After automatic rollback, `update-now` allows one deliberate retry. Removing a pin or an approval can start the failed
image again. After `kubectl rollout undo` the controller can lose track of earlier changes if it missed several
updates, restarted, ran with `--run-once` or followed more than 4,096 containers in the namespace.
