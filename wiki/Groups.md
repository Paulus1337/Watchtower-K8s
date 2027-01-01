Some apps work together, such as the parts of a network plugin. A group updates them as one release. The controller
pins the selected images and restarts the members that need them in your order. By default it tries to restore the
previous images if the rollout fails.

A group is something you make. Without the annotation below nothing on this page happens, and every other app is updated as before.

## Make a group

Put the same annotations on every member. All members are in one namespace.

| Annotation | Values | Meaning |
| --- | --- | --- |
| `watchtower-k8s/group` | `kind/name`, separated by commas | The members, in the order in which they are restarted. The kind is `daemonset` or `deployment`. 1 to 16 members. |
| `watchtower-k8s/group-witness` | `kind/name`, separated by commas | Up to 8 other apps in the same namespace. Also accepts `statefulset`. A witness cannot be a member of this group. The group only checks it. An independently followed witness can still update. |
| `watchtower-k8s/group-rollback` | `"true"`, `"false"` | Whether the group goes back after a failed update, or only reports. Without it the group follows `WATCHTOWER_ROLLBACK`, which is `true` unless you change it. |

For a network plugin with a DaemonSet `node-agent` and a Deployment `controller`, on both of them:

```yaml
metadata:
  annotations:
    watchtower-k8s/group: "daemonset/node-agent,deployment/controller"
    watchtower-k8s/group-witness: "deployment/coredns"
```

`kubectl get daemonsets,deployments -A` shows the names of yours. They depend on the plugin and on how it was installed: Calico from its plain manifest, for example, has `daemonset/calico-node` and `deployment/calico-kube-controllers`. A plugin that its own operator manages is left to that operator, with the code `Owned`.

The node agent goes first if both members need an update. Put the same group settings on both. Each member must
exist and be followed. A broken group reports `GroupInvalid` and no member updates on its own. For `kube-system`,
set `WATCHTOWER_SYSTEM_NAMESPACES=true` or include it explicitly in `--namespaces` if you use that flag.

Each member keeps its own cooldown, container selection and
[update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window).
If one member is only reported, the group is only reported.
[Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) on one member
allows one group update even with monitor-only members. Dry runs, probe requirements and
[DNS safeguards](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#dns-servers) still apply.

## How a group is updated

1. **Wait.** Normally the group waits for all cooldowns and a time when all update windows are open. Update now skips
   both once. Even then the newest image must have been known for at least 10 minutes so that images published a few
   minutes apart can go out together. The controller checks the members and witnesses and reports `GroupWaits` when
   one holds up the update.
2. **Ask.** The controller sends the proposed image changes to the API server as a dry run. If admission refuses one,
   the group waits or reports failure before starting that rollout.
3. **Pin.** The controller prepares the selected digest for each image. Kubernetes pulls images only when starting the real workload pods. A successful preview cannot guarantee a successful pull.
4. **Restart in order.** For a DaemonSet with more than one desired pod, the controller raises `minReadySeconds` to
   600 if it was lower. It restores the setting once a new pod has been Ready for a minute and the checks pass.
   The DaemonSet strategy determines how many pods can change at once.
5. **Check, then the next.** The controller checks availability, a minute of pod readiness and the target images
   before it restarts the next member that needs an update.

A group counts as one update for `--max-rollouts`. During a rollout the controller checks at least once a minute
under normal conditions. Workload and pod changes can wake it sooner.

## The checks

- Every member and every witness is available as wanted. This comes from the Kubernetes API.
- DNS: from its own pod, the controller looks up the name of the API service and wants its address in the answer.
- Network: from its own pod, it opens a TCP connection to the first port of up to four ready pods of each witness. An answer and a refusal both count, because the pod was reached. Nothing is sent.

What passes right before the first restart is the baseline. Only a check of the baseline can fail the update, so a NetworkPolicy that blocks one of them from the start does no harm. There are no test pods, no extra rights and nothing else to install. The MTU of the network is not checked: a new image does not change it, and one pod cannot prove it.

## When the new release does not come up

The controller checks for a crash, a failed image pull, a new pod that starts no container for 3 minutes, a failed
rollout or a failed baseline check. It normally waits for three consecutive observations over at least 3 minutes
before reporting `UpdateFailed`. There is also a time limit for the group.

**The way back.** With automatic rollback on, the controller applies the previous digests in reverse member order.
Each restored image field includes its previous digest. Keep that content available in the registry. Look for `UpdateRolledBack` on the members that went back.

- The group normally rests for a night after a failed update and skips that release. After a successful automatic rollback, Update now allows one retry without the night's wait. It leaves your own digest pins in place.
- A later update replaces the previous pins with the new digests.
- A manifest or GitOps sync that removes a rollback pin can start the failed image again. Check for `PinLost` and preserve the digest in your source of truth.
- When the old images do not come up in time, look for `RollbackFailed` and check which pods are still down.
- With `group-rollback: "false"`, or by default with `WATCHTOWER_ROLLBACK=false`, the controller leaves recovery to
  you. Check the message for `kubectl set image` commands or the saved digests when available.

The controller works from inside the cluster network, with the rights that it has. When a new network plugin cuts its own pod off from the API server, it cannot go back until the API server can be reached again.

## When you change a member in the middle

A member that you pause, scale to zero or pin to a digest of your own while the group is being updated stops the update: `UpdateFailed` with `GroupHeld`, the members that were restarted so far, and the commands that go back. Nothing more is changed, and the update starts again a night later when the group is whole. A tool that replaces the whole object of a member, and so takes its annotations away, stops the update in the same way.

If you undo a restart with `kubectl rollout undo`, the controller stops the update. With automatic rollback on,
it takes the group back. After the update has ended, members you take back stay as you left them until the next
new image or an explicit retry.

## What you see

| Event | On | When |
| --- | --- | --- |
| `UpdateAvailable` | member with a new image | The text mentions the group and any reason to report only. |
| `Updating` | the first member | The group starts. |
| `Updating`, `Updated` | each restarted member | Its restart and the result, with a way back when known. |
| `UpdateFailed` | one member | Why the update ended. |
| `UpdateRolledBack` | each recovered member | It runs the image of before again, held by a digest. |
| `RollbackFailed` | affected member | The way back failed or took too long. |
| `Skipped` | each member | `GroupInvalid`, `GroupWaits`, `NoWayBack` or `PinLost`, see [the codes](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#reasons-and-codes). |

The state annotation of each member has a part `g` with the group phase and progress. Check the first member for the start of the update and the individual members for their rollout results.

## Limits

- Members are Deployments and DaemonSets of one namespace.
- A container with `imagePullPolicy: Never` can hold the group. Check the selected containers and the update settings on every member.
- Automatic rollback needs a previous registry digest for the images being changed. For `Always` the registry must
  still have the previous image. Check `NoWayBack` if a member cannot provide that evidence.
- When the nodes run different images of one tag, the way back is the image that the controller applied last, if a pod runs it, and otherwise one of the others. All pods of the member get that one.
- Watchtower pins the selected images in each member template. A later tag movement cannot change the image identified by a digest.
- For private images, check each member's [registry credentials](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#private-images-on-every-node). A successful lookup by the controller cannot confirm access for a pod on a different node.
- A cooldown that is shorter than the time your publisher needs for all images of a release can split one release into two updates. The 10 minutes of step 1 cover a publisher that pushes them within minutes.
