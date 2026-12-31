## Choosing

### IfNotPresent or Always?

Both are followed, with any tag, and neither needs a setting. With both the image field keeps the tag that you wrote, so both suit [kubectl apply, Helm and GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps).

- **`IfNotPresent`** lets a pod reuse an image on its node. Once the controller has approved an image on Kubernetes
  1.36 or newer, [the policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy)
  gives new pods that digest. Without it, updating a tag needs containerd and has [limits](#limits-with-ifnotpresent).
- **`Always`** asks the registry at each start. For an unpinned tag, this can pick up an image still in its cooldown.
  It works with every supported runtime.

A CronJob is not followed, so give it `Always`: with `IfNotPresent` a node keeps starting the image that it has for the tag, for as long as it keeps that image.

Consider `IfNotPresent` for a DNS server, registry or ingress that your nodes need to pull images. For failover on
Kubernetes 1.36 or newer, the admission policy keeps the approved digest on a standby node. The node still needs
the image in its cache or a working way to pull it.

To switch an app, change the policy in your manifest or in the cluster, here for the container `web`:

```sh
kubectl patch deployment web -n default \
  -p '{"spec":{"template":{"spec":{"containers":[{"name":"web","imagePullPolicy":"IfNotPresent"}]}}}}'
```

Changing the policy changes the pod template and can trigger a rollout. Check which tag or digest the new pods use.

### Do I need a readiness probe?

Yes. A `readinessProbe` should test whether the app can serve requests. Otherwise Kubernetes can mark a broken
container Ready as soon as it starts. How many old pods stay available depends on the update strategy and replica
count. For example, a Deployment with `Recreate` stops the old pods first.

### Can it update the core apps of the cluster?

Yes, when you set `WATCHTOWER_SYSTEM_NAMESPACES=true`. Then the Deployments and DaemonSets in `kube-system`, `kube-public` and `kube-node-lease`, such as the network plugin or a storage driver, are followed like every other app, with any tag. With `--namespaces`, as in the namespaced install, that setting is not used: name `kube-system` there instead, with the Role for it.

It is off by default, because most distributions update these apps themselves, and because a new network plugin interrupts the network of a node for a moment. Set `watchtower-k8s/monitor-only: "true"` on the ones that you want to update yourself. The API server, etcd and the scheduler do not run as a Deployment or DaemonSet in most clusters, and are then not touched. A part of the control plane that does, such as a cloud controller manager, is followed as well.

For a network plugin with several parts, consider
[a group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups). Order the members as you want them updated.
Check that the controller can still reach the API server during the update. It needs that connection to roll back.

### Can it update itself?

Not with the standard install. The manifests of a release name the image by its version and digest, and an image with a digest is left alone. So the controller only changes when you apply the manifest of another release. When you let it follow a moving tag, nobody takes a failed update of the controller itself back: its Deployment has the strategy `Recreate`, so its old pod is gone when the new one does not start. Apply the manifest of the release of before then.

It does when you write a moving tag into its own Deployment, such as `latest` or `0.3`. Then it follows its own image like that of any other app, with the same cooldown. `latest` moves with every release; `0.3` moves with the patch releases of 0.3 only, so the next minor version needs a new tag; `dev` also moves with every [prerelease](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#try-a-prerelease). Give it `imagePullPolicy: Always` with that: with `IfNotPresent` another node can still hold an older controller under the tag. For the image on Docker Hub, write `docker.io/paulus1337/watchtower-k8s:latest`.

```sh
kubectl patch deployment watchtower-k8s -n watchtower-k8s -p '{
  "spec":{"template":{"spec":{"containers":[{
    "name":"watchtower-k8s","image":"ghcr.io/paulus1337/watchtower-k8s:latest","imagePullPolicy":"Always"
  }]}}}
}'
```

What that costs:

- Whoever can push that tag gets the [rights of the controller](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) in your cluster.
- Nobody tests the new version before the restart. Its signature is only checked when [a policy of your cluster](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) does that.
- Following a tag updates only the image. [Update permissions first](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself). Without ReplicaSet reads, version 0.4 cannot update Deployments, including its own.
- When the new image does not start, nobody is left to report it. Look at the pod of the controller yourself after a release.

The namespaced install only follows itself when its own namespace, `watchtower-k8s`, is among `--namespaces` and has the Role and the RoleBinding of the manifest as well. With `--all=false` the Deployment of the controller needs `watchtower-k8s/enable: "true"`, like every other app. An install that was updated from version 0.2 with `kubectl set image` alone still has the annotation `watchtower-k8s/enable: "false"` there: remove it. To have the controller on a fixed version again, apply the manifest of a release, or write a version with its digest.

### How do I freeze an app?

Pin the container by digest in your manifest and in the cluster. In this example set the shell variable `digest` to
the verified digest, including `sha256:` and all 64 hex digits. Use your own image, tag and container name.

```sh
kubectl set image -n default deployment/web "app=ghcr.io/example/app:stable@${digest:?Set digest first}"
```

New pods request that exact image with either pull policy. The controller leaves this container alone. Other
containers can still update. `DigestPinned` may appear only in the debug log. With a digest written by version
0.1 or 0.2, also set `watchtower-k8s/enable: "false"` on the app until you have checked ownership of the pin.

Check the live pod image IDs. After an automatic rollback, `applied` in the
[state annotation](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated) can name the failed
image. `pin` names the digest put back. Keep the approved image in the registry so a new node can still pull it.

`watchtower-k8s/enable: "false"` stops the controller updating the app. It cannot freeze a moving tag. A new pod
with `Always` can pull a newer image. With `IfNotPresent`,
[another app on the node](#two-apps-with-the-same-image-and-tag) can change the cached tag. On Kubernetes 1.36 or
newer, a working admission policy can keep using `watchtower-k8s/approved` on the pod template even after you
disable updates. Check that annotation too when you want the app to follow the tag again.

### Can I run several controllers?

Yes, when each has its own namespaces. Do not let two of them, or another update tool, follow the same app. Keep each Deployment at 1 replica.

## During an update

### Is my app away during an update?

Availability depends on the rollout strategy and replica count. A single-replica Deployment with the default
strategy starts a new pod before stopping the old one. `Recreate` stops the old pods first. A DaemonSet can be
unavailable on each node during replacement. StatefulSets normally update one pod at a time. Kubernetes 1.37 and
newer can allow several with `rollingUpdate.maxUnavailable` and 1.38 adds `Recreate`.

[Pulling ahead](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#the-pull) can shorten the wait.
Check `Updating` for nodes that missed the pull. A node may still need registry access when it starts the pod.

### What if the registry is down during an update?

When the tag check fails, the controller keeps the last known image. A failed required pull can stop the update
before a restart. An outage after those checks can still affect new pods. With `Always`, each start needs the
registry. With `IfNotPresent`, a cached image can suffice. The node may need to verify access again, for example
when the pod uses a different login from the one that pulled the image.

## Limits with IfNotPresent

These limits apply to an unpinned tag until the controller approves a digest and the admission policy applies it
to new pods. That needs Kubernetes 1.36 or newer. With the namespaced install, ask an administrator to add
[the policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy). See how
[the update works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#an-update-with-ifnotpresent).

There the image field keeps its tag, and every node decides for itself which image that tag is. The controller moves the tag on the nodes that run the app. Where one of the limits matters for an app, give that app `imagePullPolicy: Always`, or write a digest behind its tag.

### Several nodes and IfNotPresent

A pod that starts on a node that had no pod of the app at the last update starts what that node has under the tag. That can be an older image, after an upgrade from version 0.1 or 0.2 even the one from before those versions, because they never moved the tag of a node. A node that has nothing under the tag pulls what the tag names at that moment. The controller repairs an older image once, in its next run: the nodes that have pods now pull the tag, and the app is restarted. Right after an update it also names the pods in an `UpdateUnverified` message. If it happens again with the same image, it is repaired at most once a week. For an app whose pods often move to other nodes, use `Always`.

### Two apps with the same image and tag

Two apps using the same unpinned tag on a node can share a cached image. If one moves the tag, a new pod of the
other can get that image too, even with updates disabled, monitor-only or a longer cooldown. A working admission
policy protects containers with an approved digest. To keep a particular version yourself,
[pin the digest](#how-do-i-freeze-an-app).

### Only a digest goes back

On a node that has the new image under the tag, `kubectl rollout undo`, `kubectl apply` with an older manifest and `helm rollback` cannot bring the old image back by tag alone. Use [the command in the message](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version) to add the old digest. An automatic rollback also uses the old digest, in `watchtower-k8s/approved` where the admission policy applies or behind the tag otherwise. With `Always` the registry must still have that image. With `IfNotPresent` the node may have it cached. The controller may still need the registry to verify a platform or configuration ID.

### After a failed update

After a tag pull, a node may have the failed image under the tag. A container that restarts can pick it up.
Check for `UpdateRolledBack` or `RollbackFailed`. If the previous image is known and automatic recovery is
unavailable, use the command in the message.
[StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery)
requires an explicit opt-in.

### The tag moves before the restart

The tag on a node also stays moved when no restart follows: the tag moved on in the registry meanwhile, a node got another image than the registry names (`NodeTag`), or the pull was not done in time. A container that restarts by itself on that node starts the image that was pulled. A pull of a tag that was not finished goes on and brings what the tag names then: the `UpdateFailed` message names its pods, and deleting them ends further tries. Before Kubernetes 1.38 a pull that runs at that moment, or waits in the queue of its node, is still done: the pod stays in `Terminating` until then, and the tag moves. A node that is away with such a pull holds the update of its app back until it returns or you delete that pod.

### Nodes with CRI-O or the Docker runtime

`kubectl get nodes -o wide` shows the runtime. Without a working admission policy, the controller relies on
containerd to move the cached tag and reports `PullNeeded` on CRI-O or the Docker runtime for `IfNotPresent`.
Use `Always` or, on Kubernetes 1.36 and newer, install the admission policy for exact digests.

## Images and tags

### My tag never moves

Then nothing ever happens. Many projects never change a tag such as `1.27.3`; use `1.27`, `1` or `stable` if the publisher offers them.

### Do old images fill up my nodes?

The kubelet manages the image cache. By default it starts collecting unused images at 85% disk usage and aims
for 80%. Your nodes can use different thresholds. Disk pressure can remove images sooner. A pull container can
keep an image in use until its pod is replaced. Watchtower leaves cleanup to
[the kubelet](https://kubernetes.io/docs/concepts/architecture/garbage-collection/#containers-images).

To keep less, let the kubelet also delete every image that was not used for a week. That is a setting of the node, in the [configuration of the kubelet](https://kubernetes.io/docs/tasks/administer-cluster/kubelet-config-file/):

```yaml
apiVersion: kubelet.config.k8s.io/v1beta1
kind: KubeletConfiguration
imageMaximumGCAge: 168h
```

The age limit cannot guarantee a week of retention. Disk pressure can remove an unused image earlier. A kubelet
restart can reset its age tracking. Keep the previous image in the registry if you need to
[go back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version) on a new node.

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

New in 0.4: the controller reads the usual proxy variables. Set them on its Deployment:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s \
  HTTPS_PROXY=http://proxy.example.com:3128 NO_PROXY=registry.example.lan,10.0.0.0/8
```

- `HTTPS_PROXY` applies to HTTPS registries, webhook and OTLP destinations. `HTTP_PROXY` applies to HTTP.
  Lowercase names work too.
- The Kubernetes API is never asked through a proxy. Names without a dot, names that end with `.svc`, `.cluster.local` or `.localhost`, and loopback addresses are not either, so none of them has to be in `NO_PROXY`.
- `NO_PROXY` takes names, IP addresses, networks such as `10.0.0.0/8`, and `*` for everything. `example.lan` also covers `registry.example.lan`. A name or address may have a port.
- A proxy with a login is `http://name:password@proxy.example.com:3128`. Take that value from a Secret with `valueFrom`, because everybody who may read the Deployment can read its variables. The log only says that there is a proxy.
- The proxy must allow `CONNECT` to the destination port, including port 80 for HTTP and port 443 for HTTPS by default. This also applies when the proxy itself uses HTTPS. TLS certificates are checked inside the tunnel. If the proxy replaces a certificate, supply its CA with `--ca-file` or `WATCHTOWER_CA`.
- The proxy looks up the names, so the controller cannot see that a name leads to a private address. Where that matters, let the proxy refuse such targets.
- The name of the proxy itself is looked up as you write it, as in every other pod: `squid.tools` is the Service `squid` in the namespace `tools`.
- Your nodes pull the images themselves, so their container runtime needs its own proxy settings, as before.

A pull-through registry that answers without a login works as well: point `--registry-endpoints` to it. The path of that URL must not contain `/v2/` and must not end in `/v2`: the controller adds `/v2/` itself.

### My nodes use a mirror

When a registry mirror is behind, a pod with `Always` can start the old image and the update can end as
`UpdateUnverified`. With `IfNotPresent` and a working admission policy, nodes request the approved digest. A mirror
without that digest can still fail the pull. Without the policy, a different image from the tag pull can hold the
update with `NodeTag`. Point `--registry-endpoints` to the same mirror so the controller sees what the nodes see.

If an admission webhook rewrites the registry in app pods, check that it also covers image volumes and pull
containers. If those cannot reach the registry, `--pull-first=false` skips the pull for single apps. Without a
working admission policy that leaves `IfNotPresent` with `PullNeeded`. Groups need the pull enabled.

### My cluster has only IPv6

If your nodes cannot reach ghcr.io over IPv6, try the same release from Docker Hub. Use `install-dockerhub.yaml`
or `install-namespaced-dockerhub.yaml` for the namespaced install. The image digest is the same.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install-dockerhub.yaml
```

### A computer without a battery for its clock

Such as a Raspberry Pi. When its clock is behind at the start and is set right later, the difference counts as time that a new image has waited, so the cooldown can be shorter than a day. Have the time set before Kubernetes starts.

### Which Kubernetes versions work?

Kubernetes 1.32 to 1.38, and nothing that 1.38 removes or warns about. Kubernetes before 1.32 is not supported: the controller does not check the version and blocks nothing, but what it does there goes from unstable to not working. Use the newest patch version of your Kubernetes: several patch versions of 1.32 to 1.37 have bugs of their own that keep a pod with a good image from starting. Before you go to 1.36, correct IP addresses with leading zeros (`010.0.0.5`) or written like `::ffff:1.2.3.4` in `hostAliases` and `dnsConfig.nameservers` of your apps: from 1.36 on the API server refuses every change of such a Deployment or DaemonSet, also an update ([`patch refused`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#the-log-line-patch-refused)). Two features use a part of Kubernetes that came after 1.32. Where your cluster does not have it, the controller does what version 0.3 did, and says so once in its log:

| Feature | Needs | Without it |
| --- | --- | --- |
| [The new image on every node that the app may use](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#the-pull), before anything is restarted | Kubernetes 1.36, for apps with `Always` 1.35, and containerd 2.1 or CRI-O 1.31 | The nodes that run the app pull it. |
| [Exactly the approved image in every pod](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#an-update-with-ifnotpresent) with `IfNotPresent` | Kubernetes 1.36 and a working admission policy | With containerd the nodes running the app can pull the tag, with [limits](#limits-with-ifnotpresent). |
| Everything else | Kubernetes 1.32 | |

Deployment checks use `apps/v1` on all supported versions from Kubernetes 1.32 onward. They require `get` on
`replicasets.apps` even when using the older pull method. [Update permissions before changing the image](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself).

Earlier checks, separate from verification of a new release, included the following.

- On Kubernetes 1.38: all end-to-end tests, with the real API server and kube-controller-manager and with simulated nodes.
- On 1.37 and 1.25, in the same way: all of them but those that need a newer Kubernetes, four on 1.37 and seven on 1.25.
- On 1.36: the hard cases, on one real node with containerd 2.2.
- On that real node, a pull container moved the cached tag with containerd. The fallback relies on this behavior.
- On 1.37 and 1.38: the hard cases too, each on one real node with containerd 2.3.
- Those checks did not cover a real node older than 1.36 or Kubernetes 1.26 to 1.35.

From 1.38 on, an administrator can switch ephemeral containers off in the API server (`--disable-pod-subresources`).
That can prevent fallback pulls and checks of the app's pull secrets. Look for `pull refused`. A single app with
`Always` may still update without a pull. With `IfNotPresent` and no working admission policy, expect `PullNeeded`.
Check [DNS servers](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#dns-servers) for exceptions.

The certificate of the API server and that of its CA must have an RSA, ECDSA (P-256 or P-384) or Ed25519 key. A cluster that kubeadm 1.38 made with ML-DSA keys is not supported yet. Where `--tls-curve-preferences` of the API server (Kubernetes 1.36 and newer) limits the key exchange, it must allow X25519, P-256 or P-384.

### Windows nodes

They are not tested. Pods with `spec.os.name: windows` refuse the security settings of the pull container. So apps with `Always` are updated without the pull before, and apps with `IfNotPresent` are not updated (`PullNeeded`) before Kubernetes 1.36. A pod on a Windows node that does not name its OS gets the pull container, and there the [protection of `/proc`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#what-it-puts-into-your-pods) is missing: name the OS in such pods.
