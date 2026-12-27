The state annotation of the app has a status and often a reason per container:

```sh
kubectl get deployment web -n default -o jsonpath='{.metadata.annotations.watchtower-k8s/state}'
```

No state annotation at all means one of these: the app is not followed or is in an excluded namespace, no pod of it has started yet, all its pods were taken over from a Deployment that was deleted, the first check could not be completed or its result could not be written (see the log, for example `patch refused`), the app belongs to another controller such as an operator (`Owned`, only in the log with `--log-level=debug`, unless the app has `enable: "true"`), the object is [very large](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#limits-you-should-know), or the controller runs with `--dry-run`.

## Status

| Status | Meaning |
| --- | --- |
| `current` | It runs the newest image of its tag. Pods that took the new image by themselves, for example after `kubectl rollout restart`, count as well. With the reason `RolledBack` it runs an older digest of version 0.1 or 0.2 that was put back. |
| `pending` | A new image was found and waits. The reason says for what. |
| `available` | A new image was found, but this app is only reported. |
| `held` | This container is not updated until something changes, and the reason says what: with `DigestPinned` until you take your digest out, with `RolledBack` until the next new image, with `NodeTag` until a later try works or the tag moves, with the others until you correct something. |
| `pulling` | The new image is being pulled on the nodes, with `IfNotPresent` first by its digest and then by its tag. Nothing was restarted yet. |
| `rolling` | The pods are being replaced. |
| `failed` | The update failed. Look at the new pods. It changes when the rollout finishes after all, or with the next new image. With `IfNotPresent`, when the rollout finishes after all and at least one pod runs the new image, a pod that started another image is repaired once; when no pod runs the new image, the app is left as it is until the next new image. |
| `unverified` | The rollout finished, but not every pod is known to run the new image, or somebody else changed the app meanwhile. The `UpdateUnverified` message says which pods or containers. With `IfNotPresent` a pod that started another image is repaired once, also one whose image the registry does not know any more. When all pods report the new image later, the status becomes `current` by itself. |

## Reasons and codes

Problems are also Events of the app, with the reason `Skipped`, a code and what to do. A Warning is given once and comes again only when the codes change.

| Reason or code | Meaning | What to do |
| --- | --- | --- |
| `Cooldown` | The new image is not old enough yet, the `UpdateAvailable` message has the time. Or it waits for another container of the app, because all go out together. | Wait, or set a shorter `watchtower-k8s/cooldown`. |
| `RolloutLimit` | Another app is being updated. | Wait, or raise `--max-rollouts`. |
| `Retry` | This image could not be pulled, the pull of its tag was not done in time, or the cluster refused the update. | Look at the `UpdateFailed` message. It comes once for each image. The image is tried again every day, with `IfNotPresent` once a week after the first week; when that fails again, only the log says so, with `--log-level=debug`. |
| `Repair` | With `IfNotPresent`: a pod started another image than the one of the last update, because its node had that one under the tag. Or your manifest took a digest of version 0.1 or 0.2 out of the image field. The nodes pull the tag again, and the app is restarted once; its `Updating` message starts with `repair:`. | Nothing. [Several nodes and IfNotPresent](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#several-nodes-and-ifnotpresent) says how often. |
| `PullNeeded` | A container with `IfNotPresent` has a new image or needs a repair, but its nodes cannot be made to pull the tag: the pull is switched off (`--pull-first=false`), the cluster refuses the pull container (for example without the right on ephemeral containers), or a node of the app runs CRI-O or the Docker runtime. This container is not updated. The other containers of the app still are, and their restart starts this one again with the image that its node has under the tag. | Allow the pull, see [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access), or set `imagePullPolicy: Always` for the app. |
| `NodeTag` | A node pulled the tag and got another image than the registry names, for example through a mirror that is behind. Nothing was restarted, and the other containers of the app wait as well. It is tried again once a night, and after a week once a week. The first `UpdateFailed` message has the pods and the digest; a later try that fails is only in the log, with `--log-level=debug`. | Look at the registry mirror of the nodes, see [My nodes use a mirror](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-nodes-use-a-mirror), or set `imagePullPolicy: Always` for the app. |
| `RolledBack` | An earlier version was put back: after `kubectl rollout undo` pods of the old version still run, or an older digest of version 0.1 or 0.2 is back in the image field. | Nothing. The next new image is used again. When the status is `held`, the other containers of the app wait for it too. With `Always`, a digest of version 0.1 or 0.2 that `kubectl rollout undo` brings back counts as yours (`DigestPinned`): take it out to follow the tag again. With a plain tag, a pod that starts anew gets the new image again: to stay on the old one, use [the command that goes back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). |
| `Recalled` | You went back over several updates at once, and the registry has not answered since. | Nothing. When it answers, the image that the tag points to then counts as the one that you went back from. |
| `NamespaceHalted` | An update of another app in this namespace failed. | Repair that app, or wait a day. |
| `NotSettled` | A rollout that Watchtower-K8s did not start is not finished. Reported after 3 runs in a row. | Look at the pods; that rollout has to finish. Only a Deployment gives up by itself, after its `progressDeadlineSeconds` (10 minutes by default), and is then updated again. A Deployment that went back to an earlier pod template and hangs there is not waited for either: Kubernetes sets no deadline for such a rollout. |
| `NotRunning` | No pod of the app has started yet. Its node may be away, or its image cannot be pulled. | Look at the pods. It goes on when one has started. |
| `Paused` | The Deployment is paused. | `kubectl rollout resume`. |
| `OnDelete` | The update strategy is `OnDelete`, so a rollout would replace nothing. | Use `RollingUpdate`. |
| `Partitioned` | The StatefulSet has a partition above 0. | Set the partition to 0. |
| `ScaledToZero` | The app has no replicas, or the DaemonSet matches no node. | Scale it up. |
| `Terminating` | The app is being deleted. | Nothing. |
| `Owned` | Another controller (an operator) manages this workload and would undo changes. | Update it through the operator. If the owner is itself a Deployment, StatefulSet or DaemonSet, annotate the owner. |
| `DigestPinned` | The image field has a digest that you or another tool wrote, for example with the command that goes back. The container is left alone, and no new image is looked for. | Take the digest out when you want the tag followed again. |
| `PullPolicy` | `imagePullPolicy` is `Never`: the node never asks for a new image. | Change it, or use monitor-only. |
| `InvalidImage` | The image name cannot be read. | Correct the image name. |
| `ShortName` | The image has no registry host, such as `team/app`, and it is not certain that it comes from Docker Hub: not every pod shows it, or Docker Hub does not know the image that runs. That is so for an image that you loaded on the node yourself. | Write the image with its registry host, for Docker Hub `docker.io/team/app` or `docker.io/library/nginx`. |
| `NoPlatform` | The new image has no variant for the platforms of the cluster. This is only seen when the tag points to a list of variants: of a single image the controller does not know for which CPU it was built. | Wait for the publisher, or check `--platforms`. |
| `InvalidConfig` | An annotation that starts with `watchtower-k8s/` has a name or a value that is not valid. The app is not followed until it is corrected; there is no fallback to a default. | Correct the annotation that the Event names. |
| `StateInvalid` | The state annotation could not be read. It is built again. | Nothing. |
| `StateVersion` | The state annotation was written by a newer version. It is left alone. | Update the controller. |
| `StateLost` | The state annotation was removed after an update, and pods run an older image than the one of that update. The newer image is taken as current, so it does not wait for a second cooldown. With `IfNotPresent` the app is left as it runs until the next new image. | Find out what removes the annotation. |
| `PullSecretForbidden` | The controller may not read the pull secret of the pods. | See [Pull secrets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#pull-secrets). |
| `Superseded` | The app was changed while its rollout was open, for example by `kubectl rollout undo`. Reported as `UpdateFailed`. The app is left as it runs until the next new image. | Nothing, if it was you. |
| `GroupInvalid` | The annotations of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) are not the same text on every member, name a member that does not exist or is not followed, or cannot be read. No member is updated, not alone either. | Correct the annotations. |
| `GroupWaits` | The group has new images, but a member or a witness is not available as wanted, or a member cannot be updated now. The text in brackets says which one and why. | Repair that app. The group starts by itself. |
| `NoWayBack` | A pod of a group member reports no registry digest for a container with a new image, for example for an image that was loaded by hand. There would be nothing to go back to, so the group is not updated. | Use an image from a registry, or take that app out of the group. |
| `PinLost` | A digest that held a group on its old images after a failed update was taken out, by a manifest or a tool. The pods start the release that failed. | Write the digest in your manifest too, until there is a newer release. |
| `CheckFailed:<class>` | The registry could not be asked. The state is kept and the check comes again in the next run. Reported after 3 runs in a row. | See [the next table](#when-the-registry-cannot-be-asked). The `lookup` line in the log has the cause. |

Codes that are your own decision (`DigestPinned`, `Owned`, `PullPolicy`, `ScaledToZero`) are only in the log with `--log-level=debug`, unless the app has the annotation `watchtower-k8s/enable: "true"`. The Deployment of the controller itself is such a case: the manifests of a release pin its image by digest. `DigestPinned` is also reported when you write a digest on a container that the controller followed until then. Three codes need nothing and are only in that log as well: `NotRunning`, `ImageIDUnknown` (a pod reports no usable digest, so the digest of the tag is taken as running) and `AlreadyCurrent` (the pods run the new image already).

## When the registry cannot be asked

| Class of `CheckFailed` | Meaning | What to do |
| --- | --- | --- |
| `NotFound` | The registry does not know the tag, or no longer has the digest behind it. Some registries also answer this for private images. | Check the name, or configure credentials. |
| `Unauthorized` | The registry wants credentials, or refused them. | See [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries). |
| `RateLimited` | The registry answered 429. It is left alone for the number of seconds it asks for, 1 minute to 1 hour, or else for 5 minutes. | Use an account, or a longer `--interval`. |
| `Unreachable` | No connection, no DNS answer, a certificate that is not trusted or has expired, too slow, or an address that is not public. | Check the network, `--ca-file` and `--private-registries`. |
| `Registry` | The registry gave an answer that cannot be used, such as a server error. | Look at the registry. |
| `Budget` | Half of the pulls that this registry allows are used, and the rest is left to your nodes; or this namespace used up its share of the run. | Wait, or use an account. |
| `NodeLocal` | The image host is `localhost` or a loopback address, which means the node and not the controller. | See [Node-local registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#node-local-registries-such-as-the-microk8s-addon). |

While the image of a container with `Always` cannot be checked, the other containers of the app wait until the check works again, because a restart would pull that image without a check. A container with `IfNotPresent` holds the others up only when a new image of it was already waiting: a restart starts it again with the image that its node has. When only the controller cannot read that image and your nodes still can, name the other containers in `watchtower-k8s/containers` to update them without it. Never do that when the image is gone from the registry: the new pods could not start.
