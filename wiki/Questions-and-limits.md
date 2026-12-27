## Choosing

### IfNotPresent or Always?

Both are followed, with any tag, and neither needs a setting. With both the image field keeps the tag that you wrote, so both suit [kubectl apply, Helm and GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps).

- **`IfNotPresent`**: a pod starts the image that its node has under the tag and asks no registry for it. When a new image has waited for its cooldown, the controller has every node of the app pull the tag, and then restarts the app. So the app also starts while the registry is down. This needs nodes with containerd, and it has [limits](#limits-with-ifnotpresent): the tag belongs to the node and not to the app, and only a digest goes back to an older image.
- **`Always`**: every pod that starts takes what the tag points to at that moment, also an image that is still in its cooldown, and it needs the registry for that. It works with every container runtime.

Use `IfNotPresent` for an app that your nodes need for a pull: your own DNS server, or the registry or the ingress that its own image comes through.

To switch an app, change the policy in your manifest or in the cluster, here for the container `web`:

```sh
kubectl patch deployment web -n default -p '{"spec":{"template":{"spec":{"containers":[{"name":"web","imagePullPolicy":"IfNotPresent"}]}}}}'
```

That change replaces the pods. With `Always` the new ones pull what the tag names, with `IfNotPresent` they start what their node has under the tag.

### Do I need a readiness probe?

You should have one. Without it Kubernetes takes a container for ready as soon as it has started, so a broken image can replace all pods before anybody notices. The controller then still reports `UpdateFailed` when the pods do not stay up for a minute, but a `readinessProbe` makes Kubernetes stop at the first bad pod and keep the old ones.

### Can it update the core apps of the cluster?

Yes, when you set `WATCHTOWER_SYSTEM_NAMESPACES=true`. Then the Deployments and DaemonSets in `kube-system`, `kube-public` and `kube-node-lease`, such as the network plugin or a storage driver, are followed like every other app, with any tag. With `--namespaces`, as in the namespaced install, that setting is not used: name `kube-system` there instead, with the Role for it.

It is off by default, because most distributions update these apps themselves, and because a new network plugin interrupts the network of a node for a moment. Set `watchtower-k8s/monitor-only: "true"` on the ones that you want to update yourself. The API server, etcd and the scheduler do not run as a Deployment or DaemonSet in most clusters, and are then not touched. A part of the control plane that does, such as a cloud controller manager, is followed as well.

A network plugin with several parts, such as Calico, is best made [a group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups): its images go out as one release, the node agent first, and all of them go back when the new release does not come up.

### Can it update itself?

Not with the standard install. The manifests of a release name the image by its version and digest, and an image with a digest is left alone. So the controller only changes when you apply the manifest of another release.

It does when you write a moving tag into its own Deployment, such as `latest` or `0.3`. Then it follows its own image like that of any other app, with the same cooldown. `latest` moves with every release; `0.3` moves with the patch releases of 0.3 only, so the next minor version needs a new tag. Give it `imagePullPolicy: Always` with that: with `IfNotPresent` another node can still hold an older controller under the tag. For the image on Docker Hub, write `docker.io/paulus1337/watchtower-k8s:latest`.

```sh
kubectl patch deployment watchtower-k8s -n watchtower-k8s -p '{"spec":{"template":{"spec":{"containers":[{"name":"watchtower-k8s","image":"ghcr.io/paulus1337/watchtower-k8s:latest","imagePullPolicy":"Always"}]}}}}'
```

What that costs:

- Whoever can push that tag gets the [rights of the controller](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) in your cluster.
- Nothing is verified before the restart: no signature, and no test of the new version.
- When the new image does not start, nobody is left to report it. Look at the pod of the controller yourself after a release.

The namespaced install only follows itself when its own namespace, `watchtower-k8s`, is among `--namespaces` and has the Role and the RoleBinding of the manifest as well. With `--all=false` the Deployment of the controller needs `watchtower-k8s/enable: "true"`, like every other app. An install that was updated from version 0.2 with `kubectl set image` alone still has the annotation `watchtower-k8s/enable: "false"` there: remove it. To have the controller on a fixed version again, apply the manifest of a release, or write a version with its digest.

### How do I freeze an app?

Write the digest of the image that it has to keep behind the tag, in the cluster and in your own manifest:

```sh
kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...
```

Every pod on every node then runs exactly that image, with either pull policy, and the controller leaves the app alone (`DigestPinned`) until you take the digest out. A `Skipped` Event with `DigestPinned` confirms it. One exception: a digest that version 0.1 or 0.2 wrote into the image field is not a pin, and the next update takes it out. That also holds when you put that same digest back before this version has updated the app once. To freeze such an app, give it `watchtower-k8s/enable: "false"` as well. The digest of the image that runs now is `applied` in the [state annotation](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated). When the registry deletes that image one day, a node that does not have it cannot start the app: take the digest out in that case.

`watchtower-k8s/enable: "false"` is not enough for this. It makes the controller leave the app alone, but its image can still change. With `Always` every new pod pulls what the tag names. With `IfNotPresent` a new pod starts what its node has under the tag, and [another app or another node](#two-apps-with-the-same-image-and-tag) can change that.

### Can I run several controllers?

Yes, when each has its own namespaces. Do not let two of them, or another update tool, follow the same app. Keep each Deployment at 1 replica.

## During an update

### Is my app away during an update?

That depends on its strategy, not on this controller. A Deployment with the default strategy starts the new pod before it stops the old one. With `Recreate`, or a DaemonSet, the app is away for as long as it needs to start; the image is by then on the nodes that ran it: on all of them with `IfNotPresent`, on those of up to 8 pods with `Always`. A StatefulSet that you let the controller update restarts its pods one after the other, or all at once with the update strategy `Recreate` (Kubernetes 1.38 and newer).

### What if the registry is down during an update?

Then the nodes cannot pull, and nothing is restarted. Once an app with `IfNotPresent` is restarted, its pods start from the image that their node pulled before, without the registry. With `Always` the node asks the registry again at every start of a container, whoever starts it, and waits until it answers.

## Limits with IfNotPresent

With `IfNotPresent` the image field keeps its tag, and every node decides for itself which image that tag is. The controller moves the tag on the nodes that run the app, as [an update with IfNotPresent](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#an-update-with-ifnotpresent) describes. These limits come with that. Where one of them matters for an app, give that app `imagePullPolicy: Always`, or write a digest behind its tag.

### Several nodes and IfNotPresent

A pod that starts on a node that had no pod of the app at the last update starts what that node has under the tag. That can be an older image, after an upgrade from version 0.1 or 0.2 even the one from before those versions, because they never moved the tag of a node. A node that has nothing under the tag pulls what the tag names at that moment. The controller repairs an older image once, in its next run: the nodes that have pods now pull the tag, and the app is restarted. Right after an update it also names the pods in an `UpdateUnverified` message. If it happens again with the same image, it is repaired at most once a week. For an app whose pods often move to other nodes, use `Always`.

### Two apps with the same image and tag

The tag belongs to the node, not to the app. Two apps with the same image and tag on one node share it: when one of them is updated, a pod of the other one that starts later gets the new image as well. So `watchtower-k8s/enable: "false"`, monitor-only and a longer cooldown do not keep an app with `IfNotPresent` on its image. A digest that you write behind the tag does: [How do I freeze an app?](#how-do-i-freeze-an-app)

### Only a digest goes back

`kubectl rollout undo`, `kubectl apply` with an older manifest and `helm rollback` cannot bring the old image back, because the node has the new one under the tag. Use the command at the end of the `Updated` or `UpdateFailed` message, which writes the old digest behind the tag: [going back to the old version](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). With `Always` those three do not help either, as before.

### After a failed update

The nodes pull the tag before the restart, so after a failed update they have the image that failed under the tag. An old pod that still runs keeps its image only until one of its containers restarts. Go back with the command of the `UpdateFailed` message, or wait for the next new image, which is rolled out after its cooldown.

### The tag moves before the restart

The tag on a node also stays moved when no restart follows: the tag moved on in the registry meanwhile, a node got another image than the registry names (`NodeTag`), or the pull was not done in time. A container that restarts by itself on that node starts the image that was pulled. A pull of a tag that was not finished goes on and brings what the tag names then: the `UpdateFailed` message names its pods, and deleting them ends it. A node that is away with such a pull holds the update of its app back until it returns or you delete that pod.

### Nodes with CRI-O or the Docker runtime

That a pull container moves the tag of a node is proven on containerd only. On nodes with CRI-O or the Docker runtime, apps with `IfNotPresent` are reported with `PullNeeded` and not updated, until it is proven there as well. `kubectl get nodes -o wide` shows the runtime. Apps with `Always` are updated on every runtime as before, so use `Always` on such nodes.

## Images and tags

### My tag never moves

Then nothing ever happens. Many projects never change a tag such as `1.27.3`; use `1.27`, `1` or `stable` if the publisher offers them.

### Do old images fill up my nodes?

No. The kubelet of each node deletes images that no container uses, the longest unused first, when the disk is 85% full, until it is at 80%. A pull container stays in its pod until that pod is replaced, and its image can count as used for that long; that matters only when an update did not go on after the pull. The controller leaves this to the kubelet: it would need root on every node for it, and Kubernetes [advises against other tools](https://kubernetes.io/docs/concepts/architecture/garbage-collection/#containers-images).

To keep less, let the kubelet also delete every image that was not used for a week. That is a setting of the node, in the [configuration of the kubelet](https://kubernetes.io/docs/tasks/administer-cluster/kubelet-config-file/), from Kubernetes 1.30 on:

```yaml
apiVersion: kubelet.config.k8s.io/v1beta1
kind: KubeletConfiguration
imageMaximumGCAge: 168h
```

The version before an update then stays on the node for about a week. [Going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version) with the command of the message works after that as well, as long as the registry still has the old image. When neither the node nor the registry has it, there is no way back to it.

### What about short names such as nginx?

They mean Docker Hub in most clusters and are followed, but some nodes (CRI-O with search registries) look elsewhere first. So the controller asks Docker Hub only when all pods show that their image came from there, and otherwise reports `ShortName`: the name of an internal image is not sent.

One exception: an image that you loaded yourself on k3s (folder `agent/images`) or Docker 29 looks as if it came from Docker Hub, so its name is sent. It is not replaced, because Docker Hub does not know the image that runs, and is a `ShortName` as well. For a real Docker Hub image, write `docker.io/library/nginx`.

### What about images that I load on a node myself?

For example with `ctr image import`. The controller compares them with the image that the registry has under the same tag:

- The same image is current. Another one counts as older: at the first look it is reported and replaced after the cooldown, also when you built it yourself.
- One that you load after the first look stays until the tag moves. With `IfNotPresent` there is one exception: when the registry knows it as an older image, the controller repairs it like [a pod on another node](#several-nodes-and-ifnotpresent): the nodes pull the tag again. One with a digest that no registry knows (next point) is replaced that way at most once after each update.
- Some nodes (k3s with its folder `agent/images`, Docker 29, CRI-O) give a loaded image a digest that no registry knows: at the first look it is replaced once by the one from the registry, also when it is the same.
- An image that a node shows under another name, for example after `kind load`, cannot be compared: it counts as current until the tag moves.

For an image of your own that has to stay, use `imagePullPolicy: Never` or `watchtower-k8s/enable: "false"`, and give it a name and tag that no other app on that node pulls: [the tag belongs to the node](#two-apps-with-the-same-image-and-tag).

## Networks and nodes

### My cluster reaches the internet only through a proxy

Proxies are not supported, and proxy variables are not read. If you have a pull-through registry that answers without a login, point `--registry-endpoints` to it. The path of that URL must not contain `/v2/` and must not end in `/v2`: the controller adds `/v2/` itself.

### My nodes use a mirror

The controller cannot see that. If the mirror is behind, the nodes get the old image for the tag. With `Always` the rollout then delivers the old image and ends as `UpdateUnverified`. With `IfNotPresent` the controller sees what the node pulled: nothing is restarted, and the app is held with `NodeTag`: it is tried again once a night, and after a week once a week. Point `--registry-endpoints` to the same mirror, so that the controller sees what your nodes see.

When an admission webhook writes the mirror into the image names of your pods and the nodes cannot reach the original registry, the pull container cannot pull: such a webhook often leaves it out, so it still names the original registry. Set `--pull-first=false` then and give the apps `imagePullPolicy: Always`: without the pull, apps with `IfNotPresent` are not updated (`PullNeeded`).

### My cluster has only IPv6

ghcr.io has no IPv6 address (December 2026), so your nodes cannot pull the image of the controller from there. The same image is on Docker Hub, which has one. Every release has manifests that name it there, with the same digest: `install-dockerhub.yaml`, and `install-namespaced-dockerhub.yaml` for the namespaced install.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install-dockerhub.yaml
```

### A computer without a battery for its clock

Such as a Raspberry Pi. When its clock is behind at the start and is set right later, the difference counts as time that a new image has waited, so the cooldown can be shorter than a day. Have the time set before Kubernetes starts.

### Which Kubernetes versions work?

Kubernetes 1.25 and newer. The controller only uses parts of Kubernetes that have been stable since 1.25, and nothing that 1.38 removes or warns about. Apps with `IfNotPresent` also need [nodes with containerd](#nodes-with-cri-o-or-the-docker-runtime).

What was tested:

- On Kubernetes 1.38: all end-to-end tests, with the real API server and kube-controller-manager and with simulated nodes.
- On 1.37 and 1.25, in the same way: all of them but those that need a newer Kubernetes, four on 1.37 and seven on 1.25.
- On 1.36: the hard cases, on one real node with containerd 2.2.
- On that real node as well: that a pull container moves the tag of the node, which every update with `IfNotPresent` relies on. Not on CRI-O or the Docker runtime.
- Not tested: a real node with 1.38, and the versions in between. The source of the 1.38 kubelet was read, and no difference was found in what the controller relies on.

From 1.38 on, an administrator can switch ephemeral containers off in the API server (`--disable-pod-subresources`). The pull before an update needs them. The controller then says `pull refused` for each app, at most once a day. Apps with `Always` are updated without that pull, and a [DNS server](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#dns-servers) is only reported. Apps with `IfNotPresent` are not updated (`PullNeeded`). With `--pull-first=false` it does not ask.

The certificate of the API server must have an RSA, ECDSA or Ed25519 key. A cluster that kubeadm 1.38 made with ML-DSA keys is not supported yet.

### Windows nodes

They are not tested. Pods with `spec.os.name: windows` refuse the security settings of the pull container. So apps with `Always` are updated without the pull before, and apps with `IfNotPresent` are not updated (`PullNeeded`). A pod on a Windows node that does not name its OS gets the pull container, and there the [protection of `/proc`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#what-it-puts-into-your-pods) is missing: name the OS in such pods.
