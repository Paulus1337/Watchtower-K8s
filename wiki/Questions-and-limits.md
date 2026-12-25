## Choosing

### IfNotPresent or Always?

Both are followed, with any tag.

- **`IfNotPresent`**: only the controller decides when a new image comes. From the first update on, every pod on every node uses exactly the image whose digest is behind the tag, also after a restart and while the registry is down. That lasts as long as the digest is there: `kubectl apply` or `helm upgrade` with the plain tag takes it out, see [Helm and GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps).
- **`Always`**: your image field never changes, which suits GitOps. But every pod that starts takes what the tag points to at that moment, also an image that is still in its cooldown, and it needs the registry for that.

Use `IfNotPresent` for an app that your nodes need for a pull: your own DNS server, or the registry or the ingress that its own image comes through.

To switch an app, change the policy in your manifest or in the cluster, here for the container `web`:

```sh
kubectl patch deployment web -n default -p '{"spec":{"template":{"spec":{"containers":[{"name":"web","imagePullPolicy":"IfNotPresent"}]}}}}'
```

When you switch to `Always` in the cluster, take the `@sha256:...` out of the image field as well, or the controller goes on writing the digest there. Applying your manifest with the plain tag and `Always` does both.

### Do I need a readiness probe?

You should have one. Without it Kubernetes takes a container for ready as soon as it has started, so a broken image can replace all pods before anybody notices. The controller then still reports `UpdateFailed` when the pods do not stay up for a minute, but a `readinessProbe` makes Kubernetes stop at the first bad pod and keep the old ones.

### Can it update the core apps of the cluster?

Yes, when you set `WATCHTOWER_SYSTEM_NAMESPACES=true`. Then the Deployments and DaemonSets in `kube-system`, `kube-public` and `kube-node-lease`, such as the network plugin or a storage driver, are followed like every other app, with any tag. With `--namespaces`, as in the namespaced install, that setting is not used: name `kube-system` there instead, with the Role for it.

It is off by default, because most distributions update these apps themselves, and because a new network plugin interrupts the network of a node for a moment. Set `watchtower-k8s/monitor-only: "true"` on the ones that you want to update yourself. The API server, etcd and the scheduler do not run as a Deployment or DaemonSet in most clusters, and are then not touched. A part of the control plane that does, such as a cloud controller manager, is followed as well.

### How do I freeze an app?

With `watchtower-k8s/enable: "false"`. An app with `IfNotPresent` keeps the digest of its last update then. When the registry deletes that image one day, a node that does not have it cannot start the app: put the plain tag back in that case.

An image that you pin by digest yourself stays as well, but the last two digests that the controller used are no such pins. An app with the newest of them in its image field, also after you copied it to your manifest, is followed as before. Writing the `previous` one of the state annotation is [going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version), until the next new image. So do not keep a digest of the controller in your manifest: two updates later, applying it pins the app to that old image (`DigestPinned`).

### Can I run several controllers?

Yes, when each has its own namespaces. Do not let two of them, or another update tool, follow the same app. Keep each Deployment at 1 replica.

## During an update

### Is my app away during an update?

That depends on its strategy, not on this controller. A Deployment with the default strategy starts the new pod before it stops the old one. With `Recreate`, or a DaemonSet, the app is away for as long as it needs to start; the image is by then on the nodes that ran it, up to 8 of them. A StatefulSet that you let the controller update restarts its pods one after the other, or all at once with the update strategy `Recreate` (Kubernetes 1.38 and newer).

### What if the registry is down during an update?

An app with `IfNotPresent` starts from the image that was pulled before. With `Always` the node asks the registry again at every start of a container, whoever starts it, and waits until it answers.

## Images and tags

### My tag never moves

Then nothing ever happens. Many projects never change a tag such as `1.27.3`; use `1.27`, `1` or `stable` if the publisher offers them.

### Do old images fill up my nodes?

No. The kubelet of each node deletes images that no container uses, the longest unused first, when the disk is 85% full, until it is at 80%. The controller leaves this to the kubelet: it would need root on every node for it, and Kubernetes [advises against other tools](https://kubernetes.io/docs/concepts/architecture/garbage-collection/#containers-images).

To keep less, let the kubelet also delete every image that was not used for a week. That is a setting of the node, in the [configuration of the kubelet](https://kubernetes.io/docs/tasks/administer-cluster/kubelet-config-file/), from Kubernetes 1.30 on:

```yaml
apiVersion: kubelet.config.k8s.io/v1beta1
kind: KubeletConfiguration
imageMaximumGCAge: 168h
```

The version before an update then stays on the node for about a week. [Going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version) with the command of the message works after that as well, as long as the registry still has the old image.

### Several nodes and IfNotPresent

Until its first update an app has only the tag in its image field. A pod that starts on another node can then get an older image that this node still has under the tag. The controller sees that in its next run and writes the digest of the newest image behind the tag, which restarts the app once. It does so when the registry still knows the older image, and only with a newest image that it has known for as long as the cooldown. Otherwise the app waits for the next new image. The older image stays on the node under its own digest until the kubelet deletes it.

### What about short names such as nginx?

They mean Docker Hub in most clusters and are followed, but some nodes (CRI-O with search registries) look elsewhere first. So the controller asks Docker Hub only when all pods show that their image came from there, and otherwise reports `ShortName`: the name of an internal image is not sent.

One exception: an image that you loaded yourself on k3s (folder `agent/images`) or Docker 29 looks as if it came from Docker Hub, so its name is sent. It is not replaced, because Docker Hub does not know the image that runs, and is a `ShortName` as well. For a real Docker Hub image, write `docker.io/library/nginx`.

### What about images that I load on a node myself?

For example with `ctr image import`. The controller compares them with the image that the registry has under the same tag:

- The same image is current. Another one counts as older: at the first look it is reported and replaced after the cooldown, also when you built it yourself.
- One that you load after the first look stays until the tag moves, unless the registry knows it as an older image.
- Some nodes (k3s with its folder `agent/images`, Docker 29, CRI-O) give a loaded image a digest that no registry knows: at the first look it is replaced once by the one from the registry, also when it is the same.
- An image that a node shows under another name, for example after `kind load`, cannot be compared: it counts as current until the tag moves.

For an image of your own that has to stay, use `imagePullPolicy: Never` or `watchtower-k8s/enable: "false"`.

## Networks and nodes

### My cluster reaches the internet only through a proxy

Proxies are not supported, and proxy variables are not read. If you have a pull-through registry that answers without a login, point `--registry-endpoints` to it. The path of that URL must not contain `/v2/` and must not end in `/v2`: the controller adds `/v2/` itself.

### My nodes use a mirror

The controller cannot see that. If the mirror is behind, a rollout can deliver the old image and end as `UpdateUnverified`. Point `--registry-endpoints` to the same mirror. When an admission webhook writes the mirror into the image names of your pods and the nodes cannot reach the original registry, set `--pull-first=false` as well: such a webhook often leaves the pull container out.

### My cluster has only IPv6

ghcr.io has no IPv6 address (December 2026), so your nodes cannot pull the image of the controller from there. The same image is on Docker Hub, which has one: replace `ghcr.io/paulus1337` by `docker.io/paulus1337` in the `image` line of the manifest and leave the rest of the line as it is.

### A computer without a battery for its clock

Such as a Raspberry Pi. When its clock is behind at the start and is set right later, the difference counts as time that a new image has waited, so the cooldown can be shorter than a day. Have the time set before Kubernetes starts.

### Which Kubernetes versions work?

Kubernetes 1.25 and newer. The controller only uses parts of Kubernetes that have been stable since 1.25, and nothing that 1.38 removes or warns about.

What was tested:

- On Kubernetes 1.38 and 1.37: all end-to-end tests, with the real API server and kube-controller-manager and with simulated nodes.
- On 1.25: all of them but the six that need a newer Kubernetes, in the same way.
- On 1.36: the hard cases, on one real node with containerd 2.2.
- Not tested: a real node with 1.38, and the versions in between. The source of the 1.38 kubelet was read, and no difference was found in what the controller relies on.

From 1.38 on, an administrator can switch ephemeral containers off in the API server (`--disable-pod-subresources`). The pull before an update needs them. The controller then says `pull refused` for each app, at most once a day, and updates without that pull; a [DNS server](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#dns-servers) is only reported. With `--pull-first=false` it does not ask.

The certificate of the API server must have an RSA, ECDSA or Ed25519 key. A cluster that kubeadm 1.38 made with ML-DSA keys is not supported yet.

### Windows nodes

They are not tested. Pods with `spec.os.name: windows` refuse the security settings of the pull container, so those apps are updated without the pull before.
