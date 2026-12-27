## Which apps are updated

Every tag is followed in the same way, such as `latest`, `stable`, `edge`, `main`, `16` or `1.27`, and an image without a tag is `latest`. The controller works with both pull policies and never changes them. It never writes a digest into the image field either: the field stays exactly as you wrote it. Only a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) that goes back after a failed update gets one. The standard install does all of this by itself, without a flag and without an annotation.

| App | What happens with a new image |
| --- | --- |
| Deployment or DaemonSet with `imagePullPolicy: IfNotPresent` | Every node that runs the app pulls the tag again, so that the tag on the node names the new image. Then the pods are replaced. See [an update with IfNotPresent](#an-update-with-ifnotpresent). On nodes with another runtime than containerd the app is reported and not updated (`PullNeeded`). |
| Deployment or DaemonSet with `imagePullPolicy: Always` | Its pods are replaced, as after `kubectl rollout restart`, and every new pod pulls the tag. |
| StatefulSet | It is only reported, because many are databases that want a backup first. `watchtower-k8s/enable: "true"` has it updated as well. Make your backup before you set that: an image that was found more than a day ago is used in the next run. |
| DNS server (a container port 53) | With `IfNotPresent` it is updated like every other app with that policy, with `Always` it is only reported, see [DNS servers](#dns-servers). |
| `imagePullPolicy: Never`, an image that you pinned by digest yourself, a workload that belongs to an operator | It is left alone. An app that is only reported anyway (a StatefulSet, a DNS server that is not updated, anything with monitor-only) is reported with `Never` as well, and `enable: "true"` then leaves it alone (`PullPolicy`). |
| Watchtower-K8s itself | The manifests of a release name its image with a digest, so it is left alone like every other image with a digest. With a moving tag in its own Deployment it updates itself like any other app: read first [what that costs](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-itself). |
| Jobs, CronJobs, single pods, ReplicaSets, custom resources such as Argo Rollouts, ephemeral containers, image volumes | They are not followed. |

When your manifest has no pull policy, Kubernetes fills in `Always` for `latest` and for no tag, and `IfNotPresent` for every other tag. [Which one suits an app](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#ifnotpresent-or-always)

All containers and init containers of an app are followed. [Annotations](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations) change this for one app, [flags](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#flags-and-variables) for all apps.

### DNS servers

A node that uses a DNS server of the cluster cannot pull anything while that server restarts. So:

- With `IfNotPresent` it is updated like every other app with that policy, because every node that runs it pulls the new image before the restart. When it is down, one node that has the image is enough after half of the time, so a node that is away does not hold the update up.
- With `Always` it is only reported. The same goes for `IfNotPresent` when there is no pull before the update (`--pull-first=false`, or the cluster refuses it).
- `watchtower-k8s/enable: "true"` has one with `Always` updated too. Do that only when the nodes can use another DNS server meanwhile. One with `IfNotPresent` is never updated without the pull: with that annotation it is reported with `PullNeeded`.
- Set `watchtower-k8s/monitor-only: "true"` when it has the strategy `Recreate` and is not bound to its node: it may start on another one, which cannot pull the image then. Do the same in a cluster with the admission plugin `AlwaysPullImages`, where every pod asks the registry when it starts.

## How an update goes

1. **Look.** Once an hour the controller lists the apps that exist at that moment, and asks the registry for the digest behind the tag of each container. A digest is a fingerprint of the image; nothing is downloaded for it.
2. **Wait.** A new image gives the Event `UpdateAvailable` and waits for the cooldown of 24 hours, so that a publisher has time to withdraw a broken one.
3. **Pull.** The nodes that run the app pull the new image while the app keeps running. With `IfNotPresent` they then pull its tag as well, so that the tag on each node names the new image. When that does not work within 30 minutes, nothing is restarted: you get `UpdateFailed`, and it is tried again after a day ([times and exceptions](#the-steps-in-detail)).
4. **Replace.** All new images of the app go out in one normal Kubernetes rollout, with the strategy and the probes of the app. So its containers wait for each other.
5. **Check.** `Updated` comes when the rollout is finished and at least as many pods as before have been ready for a minute. If that does not happen in 30 minutes, or when Kubernetes gives up earlier, you get `UpdateFailed`. With `IfNotPresent` every pod must also run the new image: otherwise you get `UpdateUnverified`, and for a pod that started another image the app is repaired once.

Only one app is updated at a time (`--max-rollouts`).

**When an update fails**, the controller does not go back by itself, because only you know whether the new version has touched its data. Apps that you made [a group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) are the exception: they go back together. Kubernetes keeps the old pods as far as the strategy of the app allows. The message has the command that goes back. As long as fewer pods run than before, and for at most a day, the other apps of that namespace are not updated. The failed image is not tried again; the next new one is, after its own cooldown. With `IfNotPresent` the nodes have the failed image under the tag by then, so a container that restarts in an old pod starts it too: [go back](#going-back-to-the-old-version) with the command.

**What it remembers** is one annotation on each app, `watchtower-k8s/state`: digests, times and codes. So there is no database and no volume, waiting times and failed updates survive a restart, and the memory goes away together with the app. The only other thing that it writes is the time of the restart, `watchtower-k8s/restartedAt` on the pod template.

### An update with IfNotPresent

With `IfNotPresent` a node asks no registry when a pod starts: it starts the image that it has under the tag. A restart alone would start the old image again. So the controller has every node pull the tag first, and writes nothing into the image field for it. This is the order:

1. **The image goes to every node, by its digest.** Every node that has pods of the app pulls the new image by its digest, through a pull container in one of those pods. Nothing changes for what runs: a pull by digest does not move the tag.
2. **Every node pulls the tag.** When all these nodes have the image, the registry is asked once more. If the tag still names that image, every node pulls the tag itself, through a second pull container. Nothing is downloaded again, but the tag on the node now names the new image. The controller reads from the pull container which image the node got. When a node got another one, for example through a mirror that is behind, nothing is restarted and the app is held (`NodeTag`); it is tried again once a night, and after a week once a week.
3. **The restart.** One normal rollout, as with `Always`. The new pods start what their node has under the tag.
4. **Every pod is checked.** Every pod must run the new image. A pod that started another one is named in an `UpdateUnverified` message. That happens when it landed on a node that had no pod of the app before, so that node did not pull.
5. **One repair.** The controller then does steps 1 to 3 once more in its next run, with the nodes that have pods now; the `Updating` message of a repair starts with `repair:`. If a pod starts another image again after that, it is repaired at most once a week, until the next new image. When the registry does not know the image of a pod any more, so that nobody can say which one it is, one repair is tried right after the update; after that such a pod is left as it is.

From step 2 on the tag on the node is moved, also when no restart follows. A container that restarts by itself on that node, also in an old pod, starts the new image.

This needs three things:

- the pull before the update, `--pull-first`, which is on by default;
- the right to add pull containers to pods (`patch` on `pods/ephemeralcontainers`), which the manifests give;
- nodes with containerd. `kubectl get nodes -o wide` shows the runtime.

The standard install on nodes with containerd has all three, so there is nothing to set. Without one of them the app is reported with `PullNeeded` and not updated. That is the case for now on nodes with CRI-O or the Docker runtime. Apps with `Always` are updated everywhere. Read also [what this way cannot do](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#limits-with-ifnotpresent).

### The steps in detail

**Look**

- Every run starts with a fresh list. An app that you deleted is not in it, so its registry is not asked any more and the controller forgets it. A new app is found in the next run.
- Many tags point to a list with one image per platform. Only the images for the platforms of your nodes count, so a change for another CPU updates nothing.

**Wait**

- The clock starts when the controller first sees the image, not at a date that the image claims.
- If the tag moves on meanwhile, the newer image starts its own wait. If the tag moves back, nothing happens.
- A tag that keeps moving holds an app up for at most three cooldowns, unless another container of the app still has to wait or something else stops the update. Time in which the controller did not run counts too: when an image was waiting before a stop of days, the one that the tag has afterwards can be used at once.
- One exception, only for an app that still has a digest of version 0.1 or 0.2 in its image field: when that image is gone from the registry, the app gets the image behind the tag at once when no pod has been ready for a minute, unless you went back from that image. When the tag has the same content under a new digest, one pod that cannot start is enough.

**Pull**

- The controller adds a short-lived [ephemeral container](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/) named `watchtower-pull-...` to a pod of the app. Its only purpose is that the node pulls an image; the program in it is never started, and it gets no rights, no volumes and no secrets. See [what it puts into your pods](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#what-it-puts-into-your-pods).
- With `Always` the first 8 ready pods of the app get one, for the new image by its digest. With `IfNotPresent` every node that has pods of the app gets them: first for the image by its digest, then for the tag.
- A node also gets the images of the other followed containers when the new pod needs one that it does not have.
- A pod takes at most 3 pull containers that are not finished.
- With `Always` an app is updated without that pull in three cases, unless it is a DNS server. No pod of it has been ready for a minute, so it has nothing to lose: it goes on after half of the time. Its nodes ignore the pull container, such as virtual nodes: after half of the time as well. Or the cluster refuses the pull container, because of a missing right, an admission policy, or an API server that has ephemeral containers switched off (possible from Kubernetes 1.38 on): at once, and the log says `pull refused`.
- With `IfNotPresent` nothing is updated without it. After half of the time a node is left out when none of its pods of the app is ready, or when it ignores the pull container, and after the whole time every node that has not pulled the image. The update goes on with the other nodes, and a pod on a node that was left out is repaired afterwards. When no node is left, you get `UpdateFailed`. When the cluster refuses the pull container, or a node has another runtime than containerd, the app is reported with `PullNeeded`.
- The time for the pull is 30 minutes (`--rollout-timeout`, at least 10 minutes). With `IfNotPresent` an app with more than 15 pods gets 2 minutes per pod, at most 6 hours, and the pull of the tag may take as long again. A pull of a tag that is not done by then goes on by itself and brings what the tag names then: the `UpdateFailed` message names its pods, and deleting them ends it. When the controller did not run for a part of that time, the pull starts anew instead of failing. A pull that failed is tried again once a night; for an app with `IfNotPresent` once a week after the first week, because every try leaves a pull container in its pods until they are replaced.

**Replace**

- New pods get what the tag names at that moment: in the registry with `Always`, on their node with `IfNotPresent`. So the controller asks the registry once more right before the restart, and with `IfNotPresent` also right before the nodes pull the tag: when the tag has moved on, nothing is replaced and the newer image starts its own wait. Without an answer the update waits.
- While the new image of one container cannot go out, the other containers of the app wait as well, because a restart starts all of them again. That is so when it cannot be read or pulled, has no variant for your nodes, or is held (`NodeTag`, `RolledBack`). Two exceptions, both for a container with `IfNotPresent`, which a restart starts again with the image that its node has under the tag: one that is held with `PullNeeded`, and one whose registry cannot be read while no new image of it was waiting. They do not hold the others up.

**Check**

- With `Always` one pod that reports the new image is enough. With `IfNotPresent` every pod that reports an image of that repository has to run the new one. Otherwise you get `UpdateUnverified` with the names of those pods, and [one repair](#an-update-with-ifnotpresent).
- An app with more than 15 pods gets 2 minutes per pod instead of the 30 minutes, at most 6 hours. Twice `--rollout-timeout` after its restart (the setting counts as 10 minutes here when it is lower) it no longer counts for `--max-rollouts`, so that the others do not wait for it.
- When the controller starts in between, for example after a power cut, that time starts again. The update is still followed but no longer counted, so another app can start next to it.
- An app that was short of pods before, for example because a node is away, only has to be as good as before, with at least one ready pod. But Kubernetes itself may refuse to go on: a Deployment with `maxUnavailable: 0`, or a DaemonSet with `maxUnavailable: 1` and a node that is away, waits for the missing pod first, and the update ends as `UpdateFailed`. A higher `maxUnavailable` helps.

## Going back to the old version

Use the command at the end of the `Updated` or `UpdateFailed` message. It looks like this:

```sh
kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...
```

It writes the digest of the old image behind the tag. That works with both pull policies and on every node, because Kubernetes ignores the tag when there is a digest. A digest that you write is yours: the state of the app says `DigestPinned`, and the controller leaves the app alone **until you take the digest out**. It does not look for new images of that app meanwhile.

**To follow the tag again**, take the digest out, with the same command without `@sha256:...` or with your own manifest. Do that when the publisher has a newer image. The controller finds it in its next run and rolls it out after its cooldown. Until then the pods start what the tag names at that moment: with `Always` in the registry, with `IfNotPresent` on their node, and there that is still the image that you went back from. The annotation `watchtower-k8s/cooldown: "0"` on the app shortens that wait to the next run.

**The old digest** is also in the state annotation (`previous`), which the message names when the command would be too long, and, as `old`, in the `UpdateAvailable` line of the log. A node that no longer has the old image pulls it again, so going back works as long as the registry has that image.

**A StatefulSet**: delete the pods that do not come up afterwards. With its default settings (`RollingUpdate` and `OrderedReady`) a StatefulSet waits for such a pod for ever, also when the next new image would repair the app. Kubernetes replaces these pods itself when the StatefulSet has `podManagementPolicy: Parallel`, or the update strategy `Recreate` (Kubernetes 1.38 and newer).

**`kubectl rollout undo`, your own manifest (`kubectl apply`) and `helm rollback` do not bring the old image back**, with either pull policy: the image field has the same tag as before. With `Always` every new pod pulls the new image again, and with `IfNotPresent` the node has the new image under the tag. One exception: when a failed update of a Deployment has left its old pods running, `kubectl rollout undo` removes the new pods and keeps the old ones, until one of them is replaced or restarts. The controller then reports `RolledBack` and waits for the next new image, and the other containers of such an app wait as well.

**A later `kubectl apply`, `helm upgrade` or GitOps sync** takes your digest out again, because your own manifest has the plain tag. The pods then start the image that you went back from. Write the old digest in your own manifest as well, until there is a newer image.

**Does the controller use the image that did not suit you again?** Not while your digest is in the image field. After `kubectl rollout undo` (`RolledBack`) only when the tag goes back to it after a newer image was rolled out, or after the tag named your old image again for a while. And in two rare cases, both only when the controller was restarted in between, runs with `--run-once`, or follows more than 4,096 containers in the namespace of the app: when you changed the app more than once or went back over several versions since its last look, and when the tag named another image for a while.
