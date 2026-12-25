The state annotation of the app has a status and often a reason per container:

```sh
kubectl get deployment web -n default -o jsonpath='{.metadata.annotations.watchtower-k8s/state}'
```

No state annotation at all means one of these: the app is not followed or is in an excluded namespace, no pod of it has started yet, all its pods were taken over from a Deployment that was deleted, the first check could not be completed or its result could not be written (see the log, for example `patch refused`), the app belongs to another controller such as an operator (`Owned`, only in the log with `--log-level=debug`, unless the app has `enable: "true"`), the object is [very large](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#limits-you-should-know), or the controller runs with `--dry-run`.

## Status

| Status | Meaning |
| --- | --- |
| `current` | It runs the newest image of its tag, or the version you went back to (`RolledBack`). Pods that took the new image by themselves, for example after `kubectl rollout restart`, count as well. |
| `pending` | A new image was found and waits. The reason says for what. |
| `available` | A new image was found, but this app is only reported. |
| `held` | This container is not updated until something is corrected, or with `RolledBack` until the next new image. The reason says what. |
| `pulling` | The new image is being pulled on the nodes. Nothing was restarted yet. |
| `rolling` | The pods are being replaced. |
| `failed` | The update failed. Look at the new pods. It changes when the rollout finishes after all, or with the next new image. |
| `unverified` | The rollout finished, but no pod reported the new image, or somebody else changed the app meanwhile. |

## Reasons and codes

Problems are also Events of the app, with the reason `Skipped`, a code and what to do. A Warning is given once and comes again only when the codes change.

| Reason or code | Meaning | What to do |
| --- | --- | --- |
| `Cooldown` | The new image is not old enough yet, the `UpdateAvailable` message has the time. Or it waits for another container of the app, because all go out together. | Wait, or set a shorter `watchtower-k8s/cooldown`. |
| `RolloutLimit` | Another app is being updated. | Wait, or raise `--max-rollouts`. |
| `Retry` | This image could not be pulled, or the cluster refused the update. | Look at the `UpdateFailed` message. It comes once for each image. The image is tried again every day; when that fails again, only the log says so, with `--log-level=debug`. |
| `Repair` | The image field was put back, for example by `kubectl apply`, or a pod started an older image that its node still had under the tag. The digest is written behind the tag (again). | Nothing, or see [Helm and GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps). |
| `RolledBack` | You put an earlier version back. | Nothing. The next new image is used again. When the status is `held`, the other containers of the app wait for it too. If the registry no longer has the old image and the pods cannot start, choose another tag. An older digest works too, but then you have pinned the app yourself and it is no longer followed (`DigestPinned`). |
| `Recalled` | You went back over several updates at once, and the registry has not answered since. | Nothing. When it answers, the image that the tag points to then counts as the one that you went back from. |
| `Reverted` | Another tool put the image field back again, less than a day after it had been repaired. | See [Helm and GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps). |
| `NamespaceHalted` | An update of another app in this namespace failed. | Repair that app, or wait a day. |
| `NotSettled` | A rollout that Watchtower-K8s did not start is not finished. Reported after 3 runs in a row. | Look at the pods; that rollout has to finish. Only a Deployment gives up by itself, after its `progressDeadlineSeconds` (10 minutes by default), and is then updated again. |
| `NotRunning` | No pod of the app has started yet. Its node may be away, or its image cannot be pulled. | Look at the pods. It goes on when one has started. |
| `Paused` | The Deployment is paused. | `kubectl rollout resume`. |
| `OnDelete` | The update strategy is `OnDelete`, so a rollout would replace nothing. | Use `RollingUpdate`. |
| `Partitioned` | The StatefulSet has a partition above 0. | Set the partition to 0. |
| `ScaledToZero` | The app has no replicas, or the DaemonSet matches no node. | Scale it up. |
| `Terminating` | The app is being deleted. | Nothing. |
| `Owned` | Another controller (an operator) manages this workload and would undo changes. | Update it through the operator. If the owner is itself a Deployment, StatefulSet or DaemonSet, annotate the owner. |
| `DigestPinned` | The image has a digest that is not one of the last two that the controller used. You or another tool wrote it, or going back brought an older one back. | Remove the digest if you want the tag followed. |
| `PullPolicy` | `imagePullPolicy` is `Never`: the node never asks for a new image. | Change it, or use monitor-only. |
| `InvalidImage` | The image name cannot be read. | Correct the image name. |
| `ShortName` | The image has no registry host, such as `team/app`, and it is not certain that it comes from Docker Hub: not every pod shows it, or Docker Hub does not know the image that runs. That is so for an image that you loaded on the node yourself. | Write the image with its registry host, for Docker Hub `docker.io/team/app` or `docker.io/library/nginx`. |
| `NoPlatform` | The new image has no variant for the platforms of the cluster. This is only seen when the tag points to a list of variants: of a single image the controller does not know for which CPU it was built. | Wait for the publisher, or check `--platforms`. |
| `InvalidConfig` | An annotation that starts with `watchtower-k8s/` has a name or a value that is not valid. The app is not followed until it is corrected; there is no fallback to a default. | Correct the annotation that the Event names. |
| `StateInvalid` | The state annotation could not be read. It is built again. | Nothing. |
| `StateVersion` | The state annotation was written by a newer version. It is left alone. | Update the controller. |
| `StateLost` | The state annotation was removed after an update. The running image is taken as current, so it is not rolled twice. With `IfNotPresent` this counts as going back, so the next run says `RolledBack`. | Find out what removes the annotation. |
| `PullSecretForbidden` | The controller may not read the pull secret of the pods. | See [Pull secrets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#pull-secrets). |
| `Superseded` | The app was changed while its rollout was open, for example by `kubectl rollout undo`. Reported as `UpdateFailed`. | Nothing, if it was you. |
| `CheckFailed:<class>` | The registry could not be asked. The state is kept and the check comes again in the next run. Reported after 3 runs in a row. | See [the next table](#when-the-registry-cannot-be-asked). The `lookup` line in the log has the cause. |

Codes that are your own decision (`DigestPinned`, `Owned`, `PullPolicy`, `ScaledToZero`) are only in the log with `--log-level=debug`, unless the app has the annotation `watchtower-k8s/enable: "true"`. `DigestPinned` is also reported when the controller had written a digest in that app before. Three codes need nothing and are only in that log as well: `NotRunning`, `ImageIDUnknown` (a pod reports no usable digest, so the digest of the tag is taken as running) and `AlreadyCurrent` (the pods run the new image already).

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

While the image of one container cannot be checked, the other containers of the app wait, for at most a day. When that container has `imagePullPolicy: Always`, they wait until the check works again, because every new pod needs its image too. When only the controller cannot read that image and your nodes still can, name the other containers in `watchtower-k8s/containers` to update them without it. Never do that when the image is gone from the registry: the new pods could not start.
