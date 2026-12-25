## Which apps are updated

Every tag is followed in the same way, such as `latest`, `stable`, `edge`, `main`, `16` or `1.27`, and an image without a tag is `latest`. The controller works with both pull policies and never changes them.

| App | What happens with a new image |
| --- | --- |
| Deployment or DaemonSet with `imagePullPolicy: IfNotPresent` | The digest of the new image is written behind the tag, in the cluster only, for example `nginx:latest@sha256:4f3c...`. Without it a node would start the old image again that it already has. The tag stays the one that is followed. See also [what `kubectl apply` does then](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps). |
| Deployment or DaemonSet with `imagePullPolicy: Always` | Its pods are replaced, as after `kubectl rollout restart`. The image field stays as it is. |
| StatefulSet | It is only reported, because many are databases that want a backup first. `watchtower-k8s/enable: "true"` has it updated as well. Make your backup before you set that: an image that was found more than a day ago is used in the next run. |
| DNS server (a container port 53) | With `IfNotPresent` it is updated, with `Always` only reported, see [DNS servers](#dns-servers). |
| `imagePullPolicy: Never`, an image that you pinned by digest yourself, a workload that belongs to an operator | It is left alone. An app that is only reported anyway (a StatefulSet, a DNS server that is not updated, anything with monitor-only) is reported with `Never` as well, and `enable: "true"` then leaves it alone (`PullPolicy`). |
| Jobs, CronJobs, single pods, ReplicaSets, custom resources such as Argo Rollouts, ephemeral containers, image volumes | They are not followed. |

When your manifest has no pull policy, Kubernetes fills in `Always` for `latest` and for no tag, and `IfNotPresent` for every other tag. [Which one suits an app](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#ifnotpresent-or-always)

All containers and init containers of an app are followed. [Annotations](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations) change this for one app, [flags](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#flags-and-variables) for all apps.

### DNS servers

A node that uses a DNS server of the cluster cannot pull anything while that server restarts. So:

- With `IfNotPresent` it is updated like every other app, because the nodes that run it pull the image first, up to 8 of them. When it is down, one node that has the image is enough after half of the time, so a node that is away does not keep it down.
- With `Always` it is only reported. The same goes for `IfNotPresent` when there is no pull before the update (`--pull-first=false`, or the cluster refuses it).
- `watchtower-k8s/enable: "true"` has it updated in these cases too. Do that only when the nodes can use another DNS server meanwhile.
- Set `watchtower-k8s/monitor-only: "true"` when it has the strategy `Recreate` and is not bound to its node: it may start on another one, which cannot pull the image then. Do the same for one on more than 8 nodes, and in a cluster with the admission plugin `AlwaysPullImages`, where every pod asks the registry when it starts.

## How an update goes

1. **Look.** Once an hour the controller lists the apps that exist at that moment, and asks the registry for the digest behind the tag of each container. A digest is a fingerprint of the image; nothing is downloaded for it.
2. **Wait.** A new image gives the Event `UpdateAvailable` and waits for the cooldown of 24 hours, so that a publisher has time to withdraw a broken one.
3. **Pull.** The nodes that run the app pull the new image while the app keeps running. When a node cannot do that within 30 minutes, nothing is restarted: you get `UpdateFailed`, and it is tried again after a day ([exceptions](#the-steps-in-detail)).
4. **Replace.** All new images of the app go out in one normal Kubernetes rollout, with the strategy and the probes of the app. So its containers wait for each other.
5. **Check.** `Updated` comes when the rollout is finished and at least as many pods as before have been ready for a minute. If that does not happen in 30 minutes, or when Kubernetes gives up earlier, you get `UpdateFailed`.

Only one app is updated at a time (`--max-rollouts`).

**When an update fails**, the controller does not go back by itself, because only you know whether the new version has touched its data. Kubernetes keeps the old pods as far as the strategy of the app allows. The message has the command that goes back. As long as fewer pods run than before, and for at most a day, the other apps of that namespace are not updated. The failed image is not tried again; the next new one is, after its own cooldown.

**What it remembers** is one annotation on each app, `watchtower-k8s/state`: digests, times and codes. So there is no database and no volume, waiting times and failed updates survive a restart, and the memory goes away together with the app.

### The steps in detail

**Look**

- Every run starts with a fresh list. An app that you deleted is not in it, so its registry is not asked any more and the controller forgets it. A new app is found in the next run.
- Many tags point to a list with one image per platform. Only the images for the platforms of your nodes count, so a change for another CPU updates nothing.

**Wait**

- The clock starts when the controller first sees the image, not at a date that the image claims.
- If the tag moves on meanwhile, the newer image starts its own wait. If the tag moves back, nothing happens.
- A tag that keeps moving holds an app up for at most three cooldowns, unless another container of the app still has to wait or something else stops the update. Time in which the controller did not run counts too: when an image was waiting before a stop of days, the one that the tag has afterwards can be used at once.
- One exception: an app whose pinned image is gone from the registry gets the image behind the tag at once when no pod has been ready for a minute, unless you went back from that image. When the tag has the same content under a new digest, one pod that cannot start is enough.

**Pull**

- The controller adds a short-lived [ephemeral container](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/) named `watchtower-pull-...` with the new image to the pods of the app, at most 8 of them. Its only purpose is that the node pulls the image; the program in it is never started, and it gets no rights, no volumes and no secrets.
- A node also gets the images of the other followed containers when the new pod needs one that it does not have.
- In three cases an app is updated without that pull, unless it is a DNS server. No pod of it has been ready for a minute, so it has nothing to lose: it goes on after half of the time. Its nodes ignore the pull container, such as virtual nodes: after half of the time as well. Or the cluster refuses the pull container, because of a missing right, an admission policy, or an API server that has ephemeral containers switched off (possible from Kubernetes 1.38 on): at once, and the log says `pull refused`.

**Replace**

- With `Always`, new pods get whatever the tag points to at that moment. So the controller asks the registry once more right before: when the tag has moved on, nothing is replaced and the newer image starts its own wait. Without an answer the update waits.
- When the image of a container with `Always` cannot be read or pulled, or has no variant for your nodes, the other containers of the app wait as well, because every new pod needs that image too.

**Check**

- An app with more than 15 pods gets 2 minutes per pod instead of the 30 minutes, at most 6 hours. Twice `--rollout-timeout` after its restart (the setting counts as 10 minutes here when it is lower) it no longer counts for `--max-rollouts`, so that the others do not wait for it.
- When the controller starts in between, for example after a power cut, that time starts again. The update is still followed but no longer counted, so another app can start next to it.
- An app that was short of pods before, for example because a node is away, only has to be as good as before, with at least one ready pod. But Kubernetes itself may refuse to go on: a Deployment with `maxUnavailable: 0`, or a DaemonSet with `maxUnavailable: 1` and a node that is away, waits for the missing pod first, and the update ends as `UpdateFailed`. A higher `maxUnavailable` helps.

## Going back to the old version

Use the command of the `UpdateFailed` message. It looks like this:

```sh
kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...
```

The controller sees that you went back, reports `RolledBack` and leaves the app on the old version **until the next new image** of that tag, which is then used as usual. To stay on the old version for longer, add `watchtower-k8s/enable: "false"` after going back.

**The old digest** is also in the state annotation (`previous`), which the message names when the command would be too long, and, as `old`, in the `UpdateAvailable` line of the log.

**A StatefulSet**: delete the pods that do not come up afterwards. With its default settings (`RollingUpdate` and `OrderedReady`) a StatefulSet waits for such a pod for ever, also when the next new image would repair the app. Kubernetes replaces these pods itself when the StatefulSet has `podManagementPolicy: Parallel`, or the update strategy `Recreate` (Kubernetes 1.38 and newer).

**`kubectl rollout undo`** works as well for apps with `IfNotPresent`. It also puts the annotations of the older revision back, so add `enable: "false"` after it, not before.

**Applying your own manifest** (`kubectl apply`, `helm rollback`) works for apps with `IfNotPresent` after a **failed** update, as long as the node still has the older image under the tag.

**With `Always`, `kubectl rollout undo` and your own manifest do not help**: the image field has the same tag as before, so every new pod pulls the new image again. One exception: when a failed update of a Deployment has left its old pods running, `kubectl rollout undo` removes the new pods and keeps the old ones, until one of them is replaced. The other containers of such an app wait as well.

**A later `kubectl apply`, `helm upgrade` or GitOps sync** puts the plain tag back. With `Always` new pods then pull the image that you went back from, and with `IfNotPresent` a node that has no older image under the tag does so too. Write the old digest in your own manifest as well, until there is a newer image.

**Does the controller use the image that did not suit you again?** Only when the tag goes back to it after a newer image was rolled out, or after the tag named your old image again for a while. And in two rare cases, both only when the controller was restarted in between, runs with `--run-once`, or follows more than 4,096 containers in the namespace of the app: when you changed the app more than once or went back over several versions since its last look, and with `Always` when the tag named another image for a while.
