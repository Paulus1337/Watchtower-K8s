**The controller never writes a digest into the image field**, with either pull policy: the field stays exactly as you wrote it. In your workloads it writes two annotations and nothing else: `watchtower-k8s/state` on the workload and `watchtower-k8s/restartedAt` on the pod template. So `kubectl apply`, Helm and GitOps tools see no change of the image. There is nothing that they could put back, no tool fights with the controller, and you do not have to set anything.

The one exception is a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) that you made, when its update fails: every member goes back to the image that it ran before, with the digest of that image behind its tag, until the next release. Your tools see that change. [Write the digest in your manifest too](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups#when-the-new-release-does-not-come-up), or they take it out and the release that failed starts again.

## What your tools see

| What you do | What happens |
| --- | --- |
| `kubectl diff` | It shows no difference in the image. |
| `kubectl apply`, `helm upgrade` | The image field is what your manifest has, so nothing is put back. The two annotations stay, and nothing restarts unless you changed the pod template yourself. |
| `kubectl apply --server-side`, Helm 4 | No conflict: the controller owns its two annotations and no field of your manifest. One exception: an app that version 0.1 or 0.2 updated. The controller wrote its image field, also when the digest is gone again, so the first server-side apply that changes the image can stop with a conflict: `--force-conflicts` settles that once. |
| Argo CD or Flux with automatic sync | The image is the one of Git, so the app stays in sync. They leave the two annotations alone in their normal mode, see [below](#annotations-belong-in-git-as-well). |
| You change the tag, in your manifest or in the cluster | The new tag is followed from the next run on. With `IfNotPresent` the new pods start what their node has under that tag, or pull it when the node has nothing. |
| `kubectl rollout undo`, `helm rollback` or an older manifest, to get the old image back after an update | They do not bring it back, because the tag is the same as before. Use the command of the message: [going back to the old version](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). |

## A digest that you wrote yourself

Going back with the command of a message writes a digest behind the tag, in the cluster only. Your own manifest still has the plain tag. The same goes for every digest that you write with `kubectl set image` or `kubectl edit`.

- `kubectl apply`, `helm upgrade` (Helm 3) and GitOps tools take the digest out again. The pods then start the image of the plain tag again, and after going back that is the image that you left. Write the digest in your manifest, chart value or Git repository as well, and take it out there when you want the tag followed again.
- `kubectl apply --server-side` and Helm 4 stop with a conflict on the image field instead, because the command that wrote the digest owns that field.
- When you change the tag while a digest is behind it, remove the `@sha256:...` as well. Kubernetes ignores the tag when there is a digest, so the old image would keep running. `kubectl set image` with the new tag alone does it right.

## Digests of version 0.1 and 0.2

Versions 0.1 and 0.2 wrote the digest of the new image behind the tag of apps with `IfNotPresent`, for example `nginx:latest@sha256:4f3c...`, and an annotation `watchtower-k8s/images` on the pod template. Newer versions write neither, and take both out again:

- Such a digest stays until the next update of that container. The rollout of that update puts your plain tag back, and the next rollout that the controller starts for the app removes the annotation. Nothing is restarted only to take a digest out.
- Applying your own manifest takes the digest out at once (`kubectl apply`, `helm upgrade`, a GitOps sync). The pods then restart with what their node has under the tag, which can be an older image. The controller sees that in its next run: the nodes pull the tag, and the app is restarted once more. When all pods run the right image already, nothing happens.
- While the digest is there, `kubectl diff` shows it, and `kubectl apply --server-side` and Helm 4 stop with a conflict on the image field, as they did with version 0.2.
- With version 0.1 or 0.2, an app that you took back with the command of a message was updated again with the next new image. Now the digest of that command counts as yours: the app is reported with `DigestPinned` and stays on that image until you take the digest out.

## Annotations belong in Git as well

- Flux removes annotations that were added with `kubectl annotate`. When it also applies the manifest of the controller, it removes settings made with `kubectl set env` as well.
- Argo CD and Flux leave the annotations that the controller writes alone in their normal mode. A sync that replaces whole objects (`Replace=true` in Argo CD) removes them, which restarts the pods. The controller then starts over for that app: a new image waits for its cooldown again, and the digest to go back to is forgotten.

When Git is your source of truth for versions, a tool that updates Git fits better than this one.
