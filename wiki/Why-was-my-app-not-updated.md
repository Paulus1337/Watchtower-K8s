Inspect the last known status and reason for each container in the workload's state annotation.

```sh
kubectl get deployment web -n default -o jsonpath='{.metadata.annotations.watchtower-k8s/state}'
```

If there is no state annotation, check the controller log and the workload's labels and annotations. Check the
namespace, selector, exclusions, `watchtower-k8s/enable` and `--dry-run`. Look for an operator owner (`Owned`),
a pod that has never started, adopted pods from a deleted Deployment, a failed first check or a refused write.
Check [size limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#limits-you-should-know).

### The log line `pods not listed`

Read the `error` field. Check permission to list pods in the app namespace. For a Deployment, also check
the following.

- If Kubernetes reports `forbidden` for `replicasets.apps`, [check ReplicaSet access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#check-it-yourself).
  An image-only upgrade leaves the old permissions in place. Apply the updated Role or ClusterRole.
- For `cannot verify the ReplicaSet or its Deployment owner`, inspect the pod's and ReplicaSet's controller
  references. The pod's controller UID must equal the ReplicaSet UID, and the ReplicaSet's controller UID must
  equal the Deployment UID. A recreated object can have the same name and a different UID. Wait for Kubernetes
  to reconcile the owners. The controller skips the update until it can verify both.

### The log line `patch refused`

The API server did not take a write to the app, or gave no clear answer to it. `error` has its words.

- `status 422: ...` names a field of the app that the API server does not accept. Until you correct it, nothing can be stored on that app, so it is not updated; once a day it gets `UpdateFailed` with these words. From Kubernetes 1.36 on this happens for an IP address with leading zeros in `hostAliases` or `dnsConfig.nameservers`.
- `status 500: ... failed calling webhook ...` means that an admission webhook of your cluster that must answer (`failurePolicy: Fail`) did not. The write is tried again in the next runs. When a restart gets no clear answer for a longer time, the app gets `UpdateFailed` with `the API server gave no clear answer to the restart, nothing was restarted`, and the update is tried again the next night.
- A text about a right that is missing: see [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access).
- A text of an admission policy that denies the request: see [Signatures of your images](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images).

## Status

The state annotation keeps the last known image when a registry check fails. For each affected container that was
`current` or had no saved state, the
[scan summary and metrics](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics)
count `held` from the first failure. Other saved statuses stay visible. A successful check refreshes the count.

After the fix, [check again](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#registry-notifications).
This keeps the cooldown, window, monitor-only setting and rollback hold.
[Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) can override those once.
It still respects your digest pins, excluded apps, dry runs and rollout safety checks.

| Status | Meaning |
| --- | --- |
| `current` | At the last successful check the app ran the expected image. With `RolledBack` it can be an older image. After automatic rollback, `applied` can name the failed image and `pin` the digest restored. |
| `pending` | A new image was found and waits. The reason says for what. |
| `available` | A new image was found, but this app is only reported. |
| `held` | The reason says what prevents an update. For example, `DigestPinned` needs you to remove your digest. After automatic rollback, wait for a new image or request one retry. |
| `pulling` | The new image is being pulled on the nodes. Nothing was restarted yet. |
| `rolling` | Pods are being replaced. With `RolledBack` the controller is checking recovery. Look for `UpdateRolledBack` or `RollbackFailed`. |
| `failed` | The rollout failed. Check the new pods and Events. A delayed rollback can still start. A late successful rollout can clear the failure. See [how rollback works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#what-starts-the-next-check) and [StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery). |
| `unverified` | The rollout finished, but not every pod is known to run the new image, or somebody else changed the app meanwhile. The `UpdateUnverified` message says which pods or containers. With `IfNotPresent` a pod that started another image is repaired once, also one whose image the registry does not know any more. When all pods report the new image later, the status becomes `current` by itself. |

## Reasons and codes

Look for `Skipped` Events on the app. A warning normally appears when the set of codes changes. Some codes appear
only in the debug log. For a failed update also check `UpdateFailed`, `UpdateRolledBack` and `RollbackFailed`.

| Reason or code | Meaning | What to do |
| --- | --- | --- |
| `Cooldown` | The new image is not old enough yet, or the [update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) of the app is not open. The `UpdateAvailable` message has the time. Or it waits for another container of the app, because all go out together. | Wait, or set a shorter `watchtower-k8s/cooldown`. |
| `RolloutLimit` | The app is queued. Kubernetes reports an earlier generation or all rollout slots are taken. | Compare `status.observedGeneration` with `metadata.generation`. Watchtower waits for the current generation. Raise `--max-rollouts` only if you want more simultaneous updates. |
| `Retry` | This image could not be pulled, the pull of its tag was not done in time, or the cluster refused the update, for example because [an admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) wants a signature that the image does not have. | Look at the `UpdateFailed` message. It comes once for each image. The image is tried again every day; when that fails again, only the log says so, with `--log-level=debug`. An app with `IfNotPresent` is tried once a week after the first week where [the admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) does not work. |
| `Repair` | With `IfNotPresent` a node started an older image or your manifest removed a digest written by version 0.1 or 0.2. The controller restarts the app with its approved image. If another container updates at the same time and fails, the repaired container keeps its approved image. | Nothing. [Several nodes and IfNotPresent](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#several-nodes-and-ifnotpresent) says how often. |
| `PullNeeded` | A container with `IfNotPresent` has a new image or needs a repair. [The admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) does not work in this cluster (it needs Kubernetes 1.36 or newer), and its nodes cannot be made to pull the tag either: the pull is switched off (`--pull-first=false`), the cluster refuses the pull container (for example without the right on ephemeral containers), or a node of the app runs CRI-O or the Docker runtime. This container is not updated. The other containers of the app still are, and their restart starts this one again with the image that its node has under the tag. | Apply the whole manifest of the release on Kubernetes 1.36 or newer. Or allow the pull, see [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access). Or set `imagePullPolicy: Always` for the app. |
| `NodeTag` | Only where the admission policy does not work: a node pulled the tag and got another image than the registry names, for example through a mirror that is behind. Nothing was restarted, and the other containers of the app wait as well. It is tried again once a night, and after a week once a week. The first `UpdateFailed` message has the pods and the digest; a later try that fails is only in the log, with `--log-level=debug`. | Look at the registry mirror of the nodes, see [My nodes use a mirror](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-nodes-use-a-mirror), or set `imagePullPolicy: Always` for the app. |
| `RolledBack` | An update was taken back. A controller pin can be in the image field or in `watchtower-k8s/approved`. With only a tag, a new pod can still get the failed image. | Wait for a new image or use [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) for one retry after automatic rollback. Your own digest pins remain in place. |
| `Recalled` | You went back over several updates at once, and the registry has not answered since. | Nothing. When it answers, the image that the tag points to then counts as the one that you went back from. |
| `NamespaceHalted` | An update of another app in this namespace failed. | Repair that app, or wait a day. |
| `NotSettled` | A rollout that Watchtower-K8s did not start is not finished. Reported after 3 runs in a row. | Look at the pods; that rollout has to finish. Only a Deployment gives up by itself, after its `progressDeadlineSeconds` (10 minutes by default), and is then updated again. A Deployment that went back to an earlier pod template and hangs there is not waited for either: Kubernetes sets no deadline for such a rollout. |
| `OldPodLeft` | A Deployment with `Recreate` still has an old pod. Kubernetes waits for it to end before starting a replacement. The message names the pod and its node after 3 runs in a row. | Restore the node or confirm it is permanently offline before removing its Node object. Never use `--force` on a pod that may still run. Two writers on one volume can corrupt data. |
| `NotRunning` | No pod of the app has started yet. Its node may be away, or its image cannot be pulled. | Look at the pods. It goes on when one has started. |
| `Paused` | The Deployment is paused. | Resume it when ready, for example `kubectl rollout resume deployment/web -n default`. |
| `OnDelete` | The update strategy is `OnDelete`, so a rollout would replace nothing. | Use `RollingUpdate`. |
| `Partitioned` | The StatefulSet has a partition above 0. | Set the partition to 0. |
| `ScaledToZero` | The app has no replicas, or the DaemonSet matches no node. | Scale it up. A DaemonSet needs a node that fits its node selector, affinity and tolerations. |
| `Terminating` | The app is being deleted. | Nothing. |
| `Owned` | Another controller (an operator) manages this workload and would undo changes. | Update it through the operator. If the owner is itself a Deployment, StatefulSet or DaemonSet, annotate the owner. |
| `DigestPinned` | The image field has a digest that you or another tool wrote, for example with the command that goes back. The container is left alone, and no new image is looked for. | Take the digest out when you want the tag followed again. |
| `PullPolicy` | `imagePullPolicy` is `Never`: the node never asks for a new image. | Change it, or use monitor-only. |
| `InvalidImage` | The image name cannot be read. | Correct the image name. |
| `ShortName` | The image has no registry host, such as `team/app`, and it is not certain that it comes from Docker Hub: not every pod shows it, or Docker Hub does not know the image that runs. That is so for an image that you loaded on the node yourself. | Write the image with its registry host, for Docker Hub `docker.io/team/app` or `docker.io/library/nginx`. |
| `NoPlatform` | The new image has no variant for the platforms of the cluster. This is only seen when the tag points to a list of variants: of a single image the controller does not know for which CPU it was built. | Wait for the publisher, or check `--platforms`. |
| `InvalidConfig` | An annotation that starts with `watchtower-k8s/` has a name or a value that is not valid. The app is not followed until it is corrected; there is no fallback to a default. | Correct the annotation that the Event names. |
| `TimeZone` | The app has an [update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window), but the variable `TZ` of the controller names no time zone that it knows, so it cannot tell when the window is open. | Set `TZ` to a name such as `Europe/Amsterdam`, or remove it to use UTC. |
| `StateInvalid` | The state annotation could not be read. It is built again. | Nothing. |
| `StateVersion` | The state annotation was written by a newer version. It is left alone. | Update the controller. |
| `StateLost` | The state annotation was removed after an update, and pods run an older image than the one of that update. The newer image is taken as current, so it does not wait for a second cooldown. With `IfNotPresent` the app is left as it runs until the next new image. | Find out what removes the annotation. |
| `PullSecretForbidden` | The controller may not read the pull secret of the pods. | See [Pull secrets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#pull-secrets). |
| `Superseded` | The app was changed while its rollout was open, for example by `kubectl rollout undo`. Reported as `UpdateFailed`. The app is left as it runs until the next new image. | Nothing, if it was you. |
| `GroupInvalid` | A [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) has inconsistent or invalid settings, a missing or excluded member, a duplicate entry or a witness that is also a member. | Put the same group annotations on each member. Check the names and namespace. |
| `GroupWaits` | The group has new images, but a member or a witness is not available as wanted, or a member cannot be updated now. The text in brackets says which one and why. | Repair that app. The group starts by itself. |
| `NoWayBack` | A group member lacks a previous digest, or the registry no longer serves the previous image needed with `Always`. Automatic rollback needs a way back. | Check the pod image IDs and registry access. Restore the previous image in the registry if it was removed. |
| `PinLost` | What held an app or a group on its old images after a failed update is gone: a manifest or a tool took the digest or the annotation `watchtower-k8s/approved` out, or for a group the admission policy no longer works. The pods start the image that failed, and nothing goes back a second time. For a single app it is reported once. | Write the digest in your manifest too, until there is a newer image. |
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
| `NodeLocal` | The image host is `localhost` or a loopback address, which means the node and not the controller. | See [Node-local registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#node-local-registries). |

While the image of a container with `Always` cannot be checked, the other containers of the app wait until the check works again, because a restart would pull that image without a check. A container with `IfNotPresent` holds the others up only when a new image of it was already waiting: a restart starts it again with the image that its node has. When only the controller cannot read that image and your nodes still can, name the other containers in `watchtower-k8s/containers` to update them without it. Never do that when the image is gone from the registry: the new pods could not start.
