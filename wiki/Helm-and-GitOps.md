**Updates change the image field.** Watchtower keeps each selected tag and adds the registry digest to the regular or init container image, for example `nginx:stable@sha256:...`. It also writes `watchtower-k8s/state` on the workload and `watchtower-k8s/restartedAt` on its pod template.

For [managed CronJobs](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs), the image fields are under `spec.jobTemplate.spec.template.spec`. Keep the pins, state annotation and template marker together when reconciling your chart.

A Deployment, DaemonSet, opted-in StatefulSet, CronJob or [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups)
can go back to a previously confirmed image. Rollback restores the previous digest in the template.
Keep the pin in your source of truth if a sync would remove it. Losing a pin can start the failed image again.
`WATCHTOWER_ROLLBACK=false` changes the default. Check the app and group rollback annotations as well.

Leave both `watchtower-k8s/check-now` and `watchtower-k8s/update-now` labels out of your chart and sync rules.
Restoring either label repeats the request.
[Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now)
can bypass the cooldown and update window, update a monitor-only group or retry a rolled-back image.

## What your tools see on ordinary updates

| What you do | What happens |
| --- | --- |
| `kubectl diff` | It can show the controller-managed digest as a change from the original tag. |
| `kubectl apply`, `helm upgrade` | A manifest with the tag alone can remove the pin. Check the image after applying it. |
| Server-side apply | Inspect field ownership and resolve image conflicts before syncing. |
| Argo CD or Flux | A sync can revert image changes and restart workloads. Decide which controller owns each managed image field. |
| You change the tag | Review the digest too. Kubernetes uses the digest when both are present. |
| `kubectl rollout undo` or `helm rollback` | A revision with the old digest can restore that image. A revision with the old tag alone cannot guarantee the previous content. See [going back to the old version](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). |

## A digest that you wrote yourself

Going back with the command of a message writes a digest behind the tag, in the cluster only. Your own manifest still has the plain tag. The same goes for every digest that you write with `kubectl set image` or `kubectl edit`.

- `kubectl apply`, `helm upgrade` (Helm 3) and GitOps tools can remove the digest. A new pod can then start a cached image or the current image of the tag. Write the digest in your manifest, chart value or Git repository as well, and take it out there when you want the tag followed again.
- Server-side apply can report a conflict if another field manager owns the image. Check who owns the field
  and which digest should run before resolving it. Using `--force-conflicts` transfers ownership and can
  overwrite a rollback pin.
- When you change the tag while a digest is behind it, remove the `@sha256:...` as well. Kubernetes ignores the tag when there is a digest, so the old image would keep running. `kubectl set image` with the new tag alone does it right.

## Digests of version 0.1 and 0.2

Older builds can leave `watchtower-k8s/images` or `watchtower-k8s/approved` on pod templates. Current builds also use `watchtower-k8s/images` to identify managed pins. Keep that annotation on managed templates. Verify the digest you intend to run and preserve it in the image field before removing legacy annotations or their admission policy. Changing a pod template can trigger a rollout. Review `kubectl diff` and any GitOps drift before applying an older manifest.

## Annotations belong in Git as well

- Flux removes annotations that were added with `kubectl annotate`. When it also applies the manifest of the controller, it removes settings made with `kubectl set env` as well.
- Replacing whole objects can remove rollout state and rollback history. With the state gone, a digest in the image field can look like a user pin. Review the template and state together before replacing an app.
- If a sync reverts controller state, ignore only the controller-managed annotations on workloads and pod
  templates. Keep your own settings under version control.
- The cluster-wide 0.4 manifest includes a compatibility
  [admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy)
  and its binding. Both use `admissionregistration.k8s.io/v1`. Omit them from the synced copy on Kubernetes before 1.36
  or where the API server does not serve those resources.

When Git is your source of truth for versions, a tool that updates Git fits better than this one.
