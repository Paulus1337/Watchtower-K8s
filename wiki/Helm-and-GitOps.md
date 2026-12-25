**With `imagePullPolicy: Always` there is nothing to know**, except after [going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). The controller only adds annotations. Your image field stays as it is, and no tool fights with it.

**With `IfNotPresent`** the digest is written behind the tag in the cluster, and your own manifest does not have it. So `kubectl apply`, Helm 3 and GitOps tools put the plain tag back, and the app may restart with an older image. **To prevent that**, set `imagePullPolicy: Always` in the manifest, chart value or Git repository of that app. The price is that the node has to reach the registry whenever a pod of the app starts.

## What happens with IfNotPresent

| What you do | What happens |
| --- | --- |
| `kubectl diff` | It shows the digest as a difference. |
| `kubectl apply`, `helm upgrade` (Helm 3) | The image field gets the plain tag back, also when you changed something else. The pods restart with the older image that the node has under this tag, and a node that has none pulls the newest one. When they run another image than before, the controller writes the digest again in its next run, so the app restarts twice. Until then the state annotation has the reason `Repair`. As long as the app is up, this waits when a new image of another container with `Always` has to wait. And when a newer image of the app itself is waiting already, a controller that was restarted since the last update, runs as a CronJob, or follows more than 4,096 containers in that namespace, does not write the older digest again: it says `RolledBack`, and the app gets the newer image after its wait. |
| `kubectl apply --server-side`, Helm 4 | They stop with a conflict on the image field, because the controller owns it now. |
| Argo CD or Flux with automatic sync | They put the plain tag back every time. |
| You change the tag in the cluster, with `kubectl edit` or a dashboard | Remove the `@sha256:...` behind it as well. Kubernetes ignores the tag when there is a digest, so the old version keeps running until the next update. `kubectl set image` with the new tag alone does it right. |
| Any of these after an update that **failed** | This counts as [going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). The controller does not use the failed image again, but a node that has no older image under the tag pulls it. |

The controller writes the digest again once, in a run in which the registry answers for the tag: while the app says `CheckFailed`, the plain tag stays. When the digest holds for a day, it is forgotten. When a tool puts the field back again before that, the controller stops, reports `Reverted` and leaves the app alone for a week. After that it only goes on when there is a newer image. So it never fights with another tool.

## Annotations belong in Git as well

- Flux removes annotations that were added with `kubectl annotate`. When it also applies the manifest of the controller, it removes settings made with `kubectl set env` as well.
- Argo CD and Flux leave the annotations that the controller writes alone in their normal mode. A sync that replaces whole objects (`Replace=true` in Argo CD) removes them, which restarts the pods. After an update an app with `IfNotPresent` can then stay on the older image of its node until the next new one (`StateLost`, then `RolledBack`).

When Git is your source of truth for versions, a tool that updates Git fits better than this one.
