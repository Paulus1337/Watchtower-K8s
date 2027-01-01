Inspect the last known status and reason for each container in the workload's state annotation.

```sh
kubectl get deployment web -n default -o jsonpath='{.metadata.annotations.watchtower-k8s/state}'
```

If there is no state annotation, check the controller log and the workload's labels and annotations. Check the
namespace, selector, exclusions, `watchtower-k8s/enable` and `--dry-run`. Look for an operator owner (`Owned`),
a pod that has never started, adopted pods from a deleted Deployment, a failed first check or a refused write.
Check [size limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#limits-you-should-know).

## When Watchtower cannot read workloads

If the log says `run failed` with `error=forbidden`, Kubernetes denied workload listing (403). Watchtower cannot monitor images, update workloads or roll them back in that scan. The process stays live but unready. It retries automatically. A single `--run-once` scan exits with code 1. Configured OTLP export can still report a failed scan.

Run [`--doctor`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#check-controller-access). Check that the ServiceAccount can list Deployments, DaemonSets and StatefulSets in the selected scope. If it has access to only a few namespaces, set `WATCHTOWER_NAMESPACES` to those namespaces. A cluster-wide list requires cluster-wide access.

- `namespace not read` means the controller skipped that namespace and can continue in the others.
- `error=unauthorized` means Kubernetes rejected authentication (401). Check the ServiceAccount token and its mount before changing permissions.
- Missing patch access still allows [monitoring with read access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#patch-permissions).

## Read the scan summary

Look for `msg=summary` in the controller log after a full scan. Run [`--doctor`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#check-controller-access) separately with the controller's settings to investigate missing permissions. The last five fields describe workload coverage. The earlier status counts describe containers.

| Field | How to read it |
| --- | --- |
| `discovered` | Workloads returned by discovery before local exclusions and opt-outs. Only workloads the API returned can be counted. |
| `monitored` | Distinct workloads evaluated or checked in degraded monitoring mode. |
| `updateable` | Monitored workloads eligible for an update under the current settings and checks. The cooldown, window, rollout capacity and admission decision can still delay or block an update. |
| `skipped` | Discovered workloads outside the monitored count. This includes deliberate exclusions. |
| `degraded` | `true` means coverage was incomplete. Look for `namespace not read`, `namespace stopped`, `CronJobs not listed` or `msg=degraded` and check its `error` field. |

For example, `discovered=1 monitored=1 updateable=0 skipped=0 degraded=true` can mean a registry digest was read but Watchtower could not confirm the Deployment's pod ownership.

- `mode=skipped` identifies [invalid workload settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#invalid-workload-settings). Correct the key, location or value. A workload above the size limits or missing its template also reports `mode=skipped` when its identity is readable. A controller configuration error instead stops startup with exit code 2.
- `mode=monitor-only` means a permission or ownership check blocked updates. Watchtower can still look up eligible tags using controller credentials. `image monitored` reports `unverified` for a resolved tag or `failed` for a failed lookup. It leaves the workload untouched. A blocked group member prevents the group update. Update now cannot override this restriction.
- `workload patch not granted` or `cannot review patch permission` calls for a [grant check](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#patch-permissions). Use `--try-patch` only when you expect a named grant. If a patch returns 403, check its binding and admission rules.
- `platform discovery forbidden` means the automatic Node list was denied. Grant `list` on Nodes or configure all workload platforms. Watchtower retries discovery on the next full scan.
- A forbidden group witness read holds every member. Check access to the witness workload, its pods and any owning ReplicaSets.
- `pod watch forbidden` reports HTTP 403 and the namespace. Grant `watch` on pods there for immediate notifications. Until then, active rollouts still get a read every 60 seconds and workload events can wake them sooner. Keep `list` on pods.

### The log line `pods not listed`

Read the `error` field. Check permission to list pods in the app namespace. For a Deployment, also check
the following.

- If Kubernetes reports `forbidden` for `replicasets.apps`, [check ReplicaSet access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#check-it-yourself).
  An image-only upgrade leaves the old permissions in place. Apply the updated Role or ClusterRole. A 403 can also appear as `ReplicaSets get forbidden, Deployment ownership unverified`. Read the [limits of assumed ownership](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#replicaset-access) before considering `--assume-replicasets`.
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
| `pulling` | Watchtower is checking the image and preparing the update or repair. The kubelet pulls the approved digest when the workload pod starts. Watchtower creates no helper pods. |
| `rolling` | Pods are being replaced. With `RolledBack` the controller is checking recovery. Look for `UpdateRolledBack` or `RollbackFailed`. |
| `failed` | The rollout failed. Check the new pods and Events. A delayed rollback can still start. A late successful rollout can clear the failure. See [how rollback works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#what-starts-the-next-check) and [StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery). |
| `unverified` | The intended image could not be confirmed on the pods, ownership was unverified, or a CronJob is waiting for its matching Job result. Review the log and workload status. |

## Reasons and codes

Look for `Skipped` Events on the app. A warning normally appears when the set of codes changes. Some codes appear
only in the debug log. For a failed update also check `UpdateFailed`, `UpdateRolledBack` and `RollbackFailed`.

| Reason or code | Meaning | What to do |
| --- | --- | --- |
| `Cooldown` | The new image is not old enough yet, or the [update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) of the app is not open. The `UpdateAvailable` message has the time. Or it waits for another container of the app, because all go out together. | Wait, or set a shorter `watchtower-k8s/cooldown`. |
| `RolloutLimit` | The app is queued. Kubernetes reports an earlier generation or all rollout slots are taken. | Compare `status.observedGeneration` with `metadata.generation`. Watchtower waits for the current generation. Raise `--max-rollouts` only if you want more simultaneous updates. |
| `Retry` | Kubernetes refused a previous update or the rollout failed. | Read `UpdateFailed` and check [admission](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images), node access and the selected digest. |
| `Repair` | The observed image differs from the intended one. | Compare the template and pod image IDs. Check for another reconciler removing the pin. |
| `PullNeeded` | An earlier build required a separate pull before updating the template. | Review the installed version and use the matching manifest. Current template pins need no helper permissions. |
| `NodeTag` | An earlier build found a cached tag different from the registry result. | Check your mirror and registry. A digest pin identifies the selected image even if a cached tag differs. |
| `RolledBack` | An update was taken back. | Keep the previous digest in the template. Wait for a new candidate or use one deliberate [retry](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) on a supported workload. |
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
| `PinLost` | A rollback pin was removed. | Check the live image fields and reconcile them with your manifests before the failed image can return. |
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
