Some apps only work together: the parts of a network plugin must run the same release. A group updates them as one. Every image is pulled first, the apps are restarted one after the other in your order, and when the new release does not come up, all of them go back to the images they ran before.

A group is something you make. Without the annotation below nothing on this page happens, and every other app is updated as before.

## Make a group

Put the same annotations on every member. All members are in one namespace.

| Annotation | Values | Meaning |
| --- | --- | --- |
| `watchtower-k8s/group` | `kind/name`, separated by commas | The members, in the order in which they are restarted. The kind is `daemonset` or `deployment`. 1 to 16 members. |
| `watchtower-k8s/group-witness` | `kind/name`, separated by commas | Apps of the same namespace that must stay up while the group is updated, such as the DNS server of the cluster. Also `statefulset`. At most 8, by default none. A witness is only looked at, never changed, and need not be followed. |
| `watchtower-k8s/group-rollback` | `"true"`, `"false"` | `"false"`: do not go back after a failed update, only report. Default `"true"`. |

For Calico, on the DaemonSet `calico-node` and on the Deployment `calico-kube-controllers`:

```yaml
metadata:
  annotations:
    watchtower-k8s/group: "daemonset/calico-node,deployment/calico-kube-controllers"
    watchtower-k8s/group-witness: "deployment/coredns"
```

The node agent goes first and the controllers second, because that is the order of the list. The values must be the same text on every member, and every member of the list must exist and be followed. Otherwise every member reports `GroupInvalid`, and none of them is updated, not alone either. A group in `kube-system` needs `WATCHTOWER_SYSTEM_NAMESPACES=true`, [like every app there](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-the-core-apps-of-the-cluster).

The other annotations still count for each member: its cooldown and its containers. A group with a member that is only reported (`monitor-only`, `--dry-run`, or a [DNS server](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#dns-servers) that always pulls) is only reported as a whole.

## How a group is updated

1. **Wait.** Every new image waits for the cooldown of its member. The group starts when all of them are due and the newest was found at least 10 minutes ago, so a release that is published image by image is taken as a whole. Every member and witness must be available as wanted at that moment. If not, the members report `GroupWaits` with the reason.
2. **Pull.** Every node that runs a pod of any member pulls every new image of the group by its digest, also the images of a member that has no pod there now: its next pod may land on that node. A node that does not have the image of before pulls that one too, for the way back. The apps keep running. When a pull does not finish in the time of a rollout, 30 minutes by default, nothing was touched: you get `UpdateFailed`, and the next try is a night later.
3. **Move the tags.** Every node pulls the tags, as in [an update with IfNotPresent](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#an-update-with-ifnotpresent), also for members with `Always`. A node that gets another image than the registry names ends the update.
4. **Restart, one member after the other.** The first member of the list is restarted with a normal rollout. A DaemonSet on several nodes starts with one node: the controller raises its `minReadySeconds` to 600 for that time, and puts it back when the new pod on that first node has been ready for a minute and the checks pass. The other nodes follow at the pace of the DaemonSet. On a cluster with one node nothing is held and `minReadySeconds` is not touched.
5. **Check, then the next.** A member is done when its rollout is complete, its pods have been ready for a minute, every pod runs the new image and the checks pass. Only then the next member is restarted.

A group counts as one update for `--max-rollouts`. While it is being updated the controller looks at it once a minute.

## The checks

- Every member and every witness is available as wanted. This comes from the Kubernetes API.
- DNS: from its own pod, the controller looks up the name of the API service and wants its address in the answer.
- Network: from its own pod, it opens a TCP connection to the first port of up to four ready pods of each witness. An answer and a refusal both count, because the pod was reached. Nothing is sent.

What passes right before the first restart is the baseline. Only a check of the baseline can fail the update, so a NetworkPolicy that blocks one of them from the start does no harm. There are no test pods, no extra rights and nothing else to install. The MTU of the network is not checked: a new image does not change it, and one pod cannot prove it.

## When the new release does not come up

These count as evidence: a new pod crashes, or starts no container for 3 minutes; Kubernetes gives up on the rollout; a member or a witness of the baseline is no longer available; a check of the baseline fails; a member is not ready in the time of a rollout. Evidence that is seen in three looks in a row, over at least 3 minutes, ends the update with `UpdateFailed` on the member whose turn it was.

**The way back.** Every member gets the digest of the image that it ran before behind its tag, such as `calico/node:release-v3.33@sha256:...`, the last member first, and is restarted. This is the only time the controller writes into an image field. The nodes have those images, so no registry is needed. When every member runs its old image again, each one reports `UpdateRolledBack`.

- The release that failed is not tried again. After every update of a group that did not end well, the group rests for a night.
- The digests stay until the next new release. Then every member moves forward together, and the digests are taken out again.
- A manifest of yours or a GitOps tool that takes a digest out earlier starts the release that failed, because the node has it under the tag. The members then report `PinLost`. Write the digest in your manifest too, until there is a newer release.
- When the old images do not come up either in the time of a rollout, the members report `RollbackFailed`, with the commands to try by hand.
- With `group-rollback: "false"` nothing goes back: the message has one `kubectl set image` command per member.

The controller works from inside the cluster network, with the rights that it has. When a new network plugin cuts its own pod off from the API server, it cannot go back until the API server can be reached again.

## When you change a member in the middle

A member that you pause, scale to zero or pin to a digest of your own while the group is being updated stops the update: `UpdateFailed` with `GroupHeld`, the members that were restarted so far, and the commands that go back. Nothing more is changed, and the update starts again a night later when the group is whole. When you undo the restart of a member, for example with `kubectl rollout undo`, the group goes back as after a failure, and that release is not tried again.

## What you see

| Event | On | When |
| --- | --- | --- |
| `UpdateAvailable` | each member | A new image was found. The text ends with `with its group`. |
| `Updating` | the first member | All images are on the nodes, and the update of the group starts. |
| `Updating`, `Updated` | each member | Its restart, and its end with the command that goes back. |
| `UpdateFailed` | one member | Why the update ended. |
| `UpdateRolledBack` | each member | It runs the image of before again, held by a digest. |
| `RollbackFailed` | each member | The way back did not arrive in time. |
| `Skipped` | each member | `GroupInvalid`, `GroupWaits`, `NoWayBack` or `PinLost`, see [the codes](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#reasons-and-codes). |

The state annotation of each member has a part `g` with the phase of the update (`pull`, `tag`, `roll`, `back`), the digests of before and the result of the last update (`last`).

## Limits

- Members are Deployments and DaemonSets of one namespace.
- The pulls are needed: `--pull-first`, the right on ephemeral containers and nodes with containerd, as for [an update with IfNotPresent](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#an-update-with-ifnotpresent). Without them the group reports `GroupWaits` with `PullNeeded`. A container with `imagePullPolicy: Never` holds the group as well.
- Every pod of a member must report the registry digest of the image that it runs, or there is nothing to go back to (`NoWayBack`). An image that was loaded on a node by hand is such a case.
- When the nodes run different images of one tag, the way back is the image that the controller applied last, if a pod runs it. Otherwise the group waits.
- A new pod that lands on a node where no member of the group runs starts what that node has under the tag, as [every app with IfNotPresent](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#several-nodes-and-ifnotpresent) does. When that is an older image, the member does not come up with the new release and the group goes back. A DaemonSet in the group reaches every node; for a group without one, `imagePullPolicy: Always` on its members avoids this.
- Private images: on a node where a member has no pod, its image is pulled through a pod of another member, with the pull secrets of that pod. Give the members of a group the same pull secrets, or that pull does not finish and the group is not updated.
- A cooldown that is shorter than the time your publisher needs for all images of a release can split one release into two updates. The 10 minutes of step 1 cover a publisher that pushes them within minutes.
