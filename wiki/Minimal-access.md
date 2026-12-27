Watchtower-K8s can look at your apps, patch them, and have their pods pull an image. It has no right to read Secrets, to create or delete pods or workloads, or to run commands in a pod. The right to patch is strong all the same: read [what `patch` means](#what-patch-means). This page lists every right, what it is for, and how to give it less.

## The standard install

`install.yaml` gives the controller these five rights, in every namespace, and no other. With them it works by itself: you set no flag and no annotation.

- **Deployments, StatefulSets, DaemonSets: `get`, `list`, `patch`.** It finds your apps, writes its state on them and restarts them.
- **Pods: `list`.** It sees which image your apps run, and on which nodes.
- **Pods, ephemeral containers: `patch`.** It has a node pull an image before anything is restarted. This is what lets an app with `imagePullPolicy: IfNotPresent` be updated at all: its node starts the image that it has under the tag, until something makes it pull that tag again.
- **Events: `create`.** It tells you what it did, next to the app.
- **Nodes: `list`.** It knows the platforms of your nodes.

The [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces) gives the same rights without the last one, and only in the namespaces you choose. The tables below have the details, and what stops when a right is taken away.

## The minimum

These two rules are the least it can run with. They keep apps with `imagePullPolicy: Always` up to date. Apps with `IfNotPresent` are not updated with them, only reported (`PullNeeded`): for those the controller needs the right on ephemeral containers as well.

```yaml
rules:
  - apiGroups: [apps]
    resources: [deployments, statefulsets, daemonsets]
    verbs: [get, list, patch]
  - apiGroups: [""]
    resources: [pods]
    verbs: [list]
```

| Right | Why it is needed |
| --- | --- |
| Deployments, StatefulSets, DaemonSets: `get`, `list` | Find the apps, and read each one again when it is its turn. Keep all three kinds, also when you do not use one of them: without one, the whole namespace is skipped. |
| Deployments, StatefulSets, DaemonSets: `patch` | Write the state annotation, and restart an app with an annotation on its pod template. The image field stays as you wrote it; only a digest that 0.1 or 0.2 wrote behind a tag is taken out again. |
| Pods: `list` | See which image the pods run, on which node and with which runtime, whether they are ready, and the names of their pull secrets. |

To give it only this, and only in the namespaces you choose, take the [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces). Remove the other two rules from its Role and add `--pull-first=false` to its `args`. The price: apps with `IfNotPresent` are no longer updated. An app with `Always` gets its new image only when its pods are replaced, so some apps are away for that long. DNS servers are only reported, and there are no Events.

### What `patch` means

Kubernetes cannot limit it to a few annotations. Whoever may patch a workload can stop it, or let it run any image with every Secret and ServiceAccount of its namespace. Such a pod can also get root rights on its node, unless the namespace has a [Pod Security level](https://kubernetes.io/docs/concepts/security/pod-security-standards/) (`baseline` or `restricted`) that forbids it. The right on ephemeral containers is about as strong.

So whoever takes over this controller controls every namespace it has these rights for. With `install.yaml` that is the whole cluster, also `kube-system`: `--exclude-namespaces` is a setting, not a limit on the right. Therefore:

- Give only cluster admins access to the namespace `watchtower-k8s`.
- Use the namespaced install when you need the controller in a few namespaces only.
- Keep the fixed version of the release manifest, unless you accept the same for whoever publishes its image: with a moving tag the controller [updates itself](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself), and whoever can push that tag gets these rights.

## What the manifests add

Each of these rights is for one thing, and the last column says what stops without it. Applying `install.yaml` again, as for an update, brings back a right that you took away:

| Right | What you get for it | Without it |
| --- | --- | --- |
| Pods, ephemeral containers: `patch` | Apps with `IfNotPresent` are updated: every node that has pods of the app pulls the tag again through a short-lived pull container, and then the app is restarted. And for every app, the nodes pull the new image before anything is restarted. | Apps with `IfNotPresent` are reported (`PullNeeded`) and not updated. Apps with `Always` are updated without that step: one that stops before it starts again, such as a DaemonSet or a Deployment with `Recreate`, is away while its node pulls. DNS servers are only reported. Set `--pull-first=false` as well, or the controller goes on asking for the pull, at most once a day for each app, and the log says `pull refused`. |
| Events: `create` | The messages show up in `kubectl get events`, next to the app. | They are still in the log and go to your webhook. The log says `event not sent`. |
| Nodes: `list` (own ClusterRole `watchtower-k8s-nodes`) | It knows the platforms of your nodes. | Set `--platforms`, for example `--platforms=linux/amd64`, and delete this ClusterRole and its binding. |
| Secrets: `get`, by name (`rbac-pull-secrets.yaml`, not installed by default) | It checks private images with your pull secrets, only with `--pull-secrets`. | Private images are not checked, unless you set up [another way](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries). |

`install.yaml` gives the first three in the whole cluster. The [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces) gives the first two in the namespaces you choose, and nothing that is cluster-wide.

For example, without the right to list nodes:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_PLATFORMS=linux/amd64
kubectl delete clusterrolebinding,clusterrole watchtower-k8s-nodes
```

**Only look, change nothing**: with `--dry-run` it needs no right to write at all. Remove `patch` from the first rule as well, and read in its log what it would update. Leave `--pull-first` on for that, or apps with `IfNotPresent` show up as `PullNeeded`.

## What it never gets

- **Your Secrets.** It has no right to read or list them, except the pull secrets that you name yourself. Kubernetes does give it the whole manifest of an app, so a password that somebody wrote straight into an environment variable is in there. The controller does not use, log or send it, but such a password belongs in a Secret.
- **Create or delete.** It has no right to create or delete pods, Deployments or Jobs. Kubernetes itself replaces the pods of an app that is updated. Events are the only objects it creates.
- **Commands, logs or connections.** No `exec`, no logs, no port-forward. Only the right on ephemeral containers reaches into a running pod. The pull container that the controller adds with it is there for its image alone: its command is a path below `/proc`, where a Linux node shows its own files and not those of the image, so nothing of the image ever runs, and it gets no rights, no volumes and no secrets. Without that right, apps with `IfNotPresent` are not updated.
- **Anything else in the cluster.** No ConfigMaps, Services, volumes, Namespaces, ServiceAccounts, Roles, ReplicaSets or Leases.
- **The machines behind your nodes.** Its own pod has no Docker or containerd socket, no host path and no host network. The nodes pull images themselves, as always. The controller runs as a normal user, without capabilities, in a read-only container.
- **An open port.** Nothing connects to it, it only makes connections itself: [what it talks to](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy).

It also never watches your cluster. Every run starts with a fresh list of the apps that exist at that moment, and in between it is quiet, except while an update is on its way.

## Check it yourself

This shows everything it may do in the namespace `default`. After the namespaced install, name one of the namespaces you chose there:

```sh
kubectl auth can-i --list -n default --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
```

Every ServiceAccount in a cluster has the lines with `selfsubject`, those with a path, and in newer versions of Kubernetes `clustertrustbundles` (public certificates). A line `*.*` with `[*]` means that it may do everything, see below.

### Does your cluster enforce these rights?

RBAC manifests protect nothing when the API server does not enforce RBAC. MicroK8s without its `rbac` addon is such a cluster: there, every pod with a token may do everything. Check it with a ServiceAccount that should have no rights:

```sh
kubectl auth can-i list secrets --as=system:serviceaccount:default:default -A
```

`no` is good. `yes` means that RBAC is off, or that this ServiceAccount was given far too much. On MicroK8s, `microk8s enable rbac` switches it on. Apps that use the Kubernetes API without rights of their own stop working then, so check your other apps first.
