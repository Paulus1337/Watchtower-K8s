**Ordinary updates keep your image field unchanged.** The controller writes `watchtower-k8s/state` on the workload and `watchtower-k8s/restartedAt` on the pod template. With `IfNotPresent` and the admission policy it also writes `watchtower-k8s/approved` on that template. `kubectl apply`, Helm and GitOps tools see no change to the image.

A Deployment, DaemonSet, opted-in StatefulSet or [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups)
can go back to an old image. A rollback can add a digest to the image field or change `watchtower-k8s/approved`.
Keep the pin in your source of truth if a sync would remove it. Losing a pin can start the failed image again.
`WATCHTOWER_ROLLBACK=false` changes the default. Check the app and group rollback annotations as well.

Leave both `watchtower-k8s/check-now` and `watchtower-k8s/update-now` labels out of your chart and sync rules.
Restoring either label repeats the request.
[Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now)
can bypass the cooldown and update window, update a monitor-only group or retry a rolled-back image.

## What your tools see on ordinary updates

| What you do | What happens |
| --- | --- |
| `kubectl diff` | It shows no difference in the image. |
| `kubectl apply`, `helm upgrade` | The image field is what your manifest has, so nothing is put back. The annotations stay, and nothing restarts unless you changed the pod template yourself. |
| Server-side apply | Check managed fields if a previous update or rollback wrote the image field. |
| Argo CD or Flux with automatic sync | The image is the one of Git, so the app stays in sync. They leave the annotations alone in their normal mode, see [below](#annotations-belong-in-git-as-well). |
| You change the tag, in your manifest or in the cluster | The new tag is followed from the next run on. With `IfNotPresent` the new pods start what their node has under that tag, or pull it when the node has nothing. |
| `kubectl rollout undo` | See the conditions for restoring an approved digest below. |
| `helm rollback` or an older manifest, to get the old image back after an update | They do not bring it back, because the tag is the same as before. Use the command of the message: [going back to the old version](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). |

For `IfNotPresent`, `kubectl rollout undo` can restore the old image if the old pod template includes the matching
`watchtower-k8s/approved` annotation and the admission policy still applies it. A moving tag alone cannot do that.

## A digest that you wrote yourself

Going back with the command of a message writes a digest behind the tag, in the cluster only. Your own manifest still has the plain tag. The same goes for every digest that you write with `kubectl set image` or `kubectl edit`.

- `kubectl apply`, `helm upgrade` (Helm 3) and GitOps tools take the digest out again. The pods then start the image of the plain tag again, and after going back that is the image that you left. Write the digest in your manifest, chart value or Git repository as well, and take it out there when you want the tag followed again.
- Server-side apply can report a conflict if another field manager owns the image. Check who owns the field
  and which digest should run before resolving it. Using `--force-conflicts` transfers ownership and can
  overwrite a rollback pin.
- When you change the tag while a digest is behind it, remove the `@sha256:...` as well. Kubernetes ignores the tag when there is a digest, so the old image would keep running. `kubectl set image` with the new tag alone does it right.

## Digests of version 0.1 and 0.2

Versions 0.1 and 0.2 wrote the digest of the new image behind the tag of apps with `IfNotPresent`, for example `nginx:latest@sha256:4f3c...`, and an annotation `watchtower-k8s/images` on the pod template. Ordinary updates now remove those legacy pins and records. An automatic rollback can write its own pin and record.

- Such a digest stays until the next update of that container. The rollout of that update puts your plain tag back, and the next rollout that the controller starts for the app removes the annotation. Nothing is restarted only to take a digest out.
- Applying your own manifest takes the digest out at once (`kubectl apply`, `helm upgrade`, a GitOps sync). The pods then restart with what their node has under the tag, which can be an older image. The controller sees that in its next run: the nodes pull the tag, and the app is restarted once more. When all pods run the right image already, nothing happens.
- While the digest is there, `kubectl diff` shows it, and `kubectl apply --server-side` and Helm 4 can report a conflict on the image field, as they did with version 0.2.
- With version 0.1 or 0.2, an app that you took back with the command of a message was updated again with the next new image. Now the digest of that command counts as yours: the app is reported with `DigestPinned` and stays on that image until you take the digest out.

## Annotations belong in Git as well

- Flux removes annotations that were added with `kubectl annotate`. When it also applies the manifest of the controller, it removes settings made with `kubectl set env` as well.
- Argo CD and Flux leave the annotations that the controller writes alone in their normal mode. A sync that replaces whole objects (`Replace=true` in Argo CD, `kubectl replace`, `helm upgrade --force`, some Terraform providers) removes them, which restarts the pods. The controller then starts over for that app: a new image waits for its cooldown again, and the digest to go back to is forgotten. An app with `IfNotPresent` starts what its node has under the tag, until its next update.
- If a sync reverts controller state, ignore only the controller-managed annotations on workloads and pod
  templates. Keep your own settings under version control.
- The 0.4 manifest includes an
  [admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy)
  and its binding. Both use `admissionregistration.k8s.io/v1`. Omit them from the synced copy on Kubernetes before 1.36
  or where the API server does not serve those resources.

When Git is your source of truth for versions, a tool that updates Git fits better than this one.
