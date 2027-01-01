## Choosing

### IfNotPresent or Always?

Watchtower follows tags with either policy. When it updates an image, the template keeps the selected tag and adds the registry digest. Check how [Helm or GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps) handles the new image field.

- **`IfNotPresent`** lets a pod reuse the selected digest if the node has it. An unpinned tag can still identify an older image on a node. See [limits](#limits-with-ifnotpresent).
- **`Always`** asks the registry at each start. For an unpinned tag, this can pick up an image still in its cooldown.
  It works with every supported runtime.

CronJobs are off by default. For a moving tag, `Always` checks the registry when a container starts. With `IfNotPresent`, the node can keep using its cached image. [Opt in to CronJob updates](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs) to pin images for future runs. Either pull policy stays in place. The digest selects the image even with `Always`.

A DNS server, registry or ingress can be part of the path a node uses to fetch the image. Keep an independent path available while updating it. A standby node needs either the selected image or a working way to pull it.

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
- Following a tag updates only the image. [Update permissions first](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself). By default version 0.4 needs ReplicaSet reads to update Deployments, including its own.
- Both supplied Deployments use one replica and `Recreate`. If the new image never starts, no running controller remains to roll itself back. From outside the controller, restore a known-good release image by digest and check `kubectl rollout status -n watchtower-k8s deployment/watchtower-k8s`. Reverting to the same moving tag can fetch the same broken image.

The namespaced install only follows itself when its own namespace, `watchtower-k8s`, is among `--namespaces` and has the Role and the RoleBinding of the manifest as well. With `--all=false` the Deployment of the controller needs `watchtower-k8s/enable: "true"`, like every other app. An install that was updated from version 0.2 with `kubectl set image` alone still has the annotation `watchtower-k8s/enable: "false"` there: remove it. To have the controller on a fixed version again, apply the manifest of a release, or write a version with its digest.

### How do I freeze an app?

Pin the container by digest in your manifest and in the cluster. In this example set the shell variable `digest` to
the verified digest, including `sha256:` and all 64 hex digits. Use your own image, tag and container name.

```sh
kubectl set image -n default deployment/web "app=ghcr.io/example/app:stable@${digest:?Set digest first}"
```

New pods request that exact image with either pull policy. A digest that you set yourself can show `DigestPinned` in the debug log. If the digest matches an existing controller pin, use `watchtower-k8s/enable: "false"` to freeze the whole workload. A pin that belongs to the controller can still be updated.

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

### Why does a running controller report degraded coverage?

The controller can keep checking other apps while one namespace or workload needs attention. Read the [summary](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#read-the-scan-summary) and run [`--doctor`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#check-controller-access). Missing patch permission or unverifiable Deployment ownership can limit an app to registry monitoring. A misplaced Watchtower label can cause a skip. A one-shot run with incomplete coverage exits with code 1.

### Do I need Node and pod watch permissions?

With `--platforms=auto`, a denied Node list leaves Watchtower monitoring tags without updating workloads. It checks access again on the next full scan. If you prefer to withhold this permission, supply all supported platforms, for example `--platforms=linux/amd64,linux/arm64`. The diagnostic command skips Node discovery with explicit platforms unless StatefulSet eviction is enabled. Eviction still requires a Node health check.

If the API server returns 403 for a pod watch, active rollouts still get periodic checks every 60 seconds. A workload status event can trigger a read sooner. The separate 30-second fallback checks request labels when their watches are unavailable. Neither interval changes the registry scan schedule.

If a Kubernetes Node list contains an unreadable or oversized item, Watchtower reports `incomplete node list`. It cannot verify all platforms from a partial response. Check the Node objects and run `--doctor` before retrying.

## During an update

### Is my app away during an update?

Availability depends on the rollout strategy and replica count. A single-replica Deployment with the default
strategy starts a new pod before stopping the old one. `Recreate` stops the old pods first. A DaemonSet can be
unavailable on each node during replacement. StatefulSets normally update one pod at a time. Kubernetes 1.37 and
newer can allow several with `rollingUpdate.maxUnavailable` and 1.38 adds `Recreate`.

A replacement pod may need to download the image before it becomes Ready. [Kubernetes handles this pull](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#the-pull) and its duration depends on image size, registry access and the node cache.

### What if the registry is down during an update?

When a tag check fails, Watchtower keeps the last known image. If the registry becomes unavailable after the template changes, a new pod can still fail to start. With `Always`, each start checks the registry. With `IfNotPresent`, a cached digest may suffice. Keep the previous image available in case you need to roll back.

## Limits with IfNotPresent

The [updated image field](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#an-update-with-ifnotpresent) contains the selected digest. A fresh pod can reuse an existing copy of that digest with `IfNotPresent`. It cannot satisfy a digest pin with a different image under the same tag. The original, unpinned tag can still use the node cache before the first update or if you remove the pin.

### Several nodes and IfNotPresent

Kubernetes chooses where pods run. A new node must be able to pull the selected digest for its platform. Check node network access, the platform list and registry credentials if a pod cannot start. Watchtower does not populate standby nodes.

### Two apps with the same image and tag

Unpinned templates can share a cached image on the same node. Pin the desired digest to keep one app independent of tag changes. Controller-managed pins apply to the selected regular and init containers.

### Only a digest goes back

Restoring a previous tag without its digest cannot guarantee the previous image. Keep the previous digest available in the registry.

### After a failed update

Check the workload Events, pod image IDs and [rollback status](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). An external sync that removes the restored digest can bring back the failed image.

### Nodes with CRI-O or the Docker runtime

Watchtower uses Kubernetes image fields. It needs no runtime socket and does not change a node's cached tags. Check that the runtime supports the selected image and that the node can reach the registry.

## Images and tags

### My tag never moves

Then nothing ever happens. Many projects never change a tag such as `1.27.3`; use `1.27`, `1` or `stable` if the publisher offers them.

### Do old images fill up my nodes?

The kubelet manages the image cache. By default it starts collecting unused images at 85% disk usage and aims
for 80%. Your nodes can use different thresholds. Disk pressure can remove images sooner. Watchtower leaves cleanup to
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
- One that you load after the first look stays until the tag moves. With `IfNotPresent` there is one exception: when the registry knows it as an older image, the controller repairs it like [a pod on another node](#several-nodes-and-ifnotpresent): Watchtower pins the current digest in the template. One with a digest that no registry knows (next point) is replaced that way at most once after each update.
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

Point `--registry-endpoints` to the same mirror so the controller sees what the nodes see. The mirror must serve the selected digest for each platform. If a webhook rewrites the registry in new pods, check that it preserves the digest in both regular and init containers. A missing digest can block the rollout.

### My cluster has only IPv6

If your nodes cannot reach ghcr.io over IPv6, try the same release from Docker Hub. Use `install-dockerhub.yaml`
or `install-namespaced-dockerhub.yaml` for the namespaced install. The image digest is the same.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install-dockerhub.yaml
```

### A computer without a battery for its clock

Such as a Raspberry Pi. When its clock is behind at the start and is set right later, the difference counts as time that a new image has waited, so the cooldown can be shorter than a day. Have the time set before Kubernetes starts.

### Which Kubernetes versions work?

The 0.4 development target is Kubernetes 1.32 through 1.38. The minimum is 1.32. `--doctor` reports an unsupported version on older releases. Image pins work through normal Kubernetes workload templates. Only the compatibility policy for older `watchtower-k8s/approved` records requires Kubernetes 1.36 or newer.

Deployment checks use `apps/v1` on all supported versions from Kubernetes 1.32 onward. By default they require `get` on
`replicasets.apps`. The [limited fallback](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#replicaset-access) applies only to a forbidden read for ungrouped Deployments with a nonempty selector using `IfNotPresent` or `Always`. [Update permissions before changing the image](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself).

Earlier release checks used both simulated and real nodes. Those results do not verify the current development tree. Check the release notes for your specific build.

The certificate of the API server and that of its CA must have an RSA, ECDSA (P-256 or P-384) or Ed25519 key. A cluster that kubeadm 1.38 made with ML-DSA keys is not supported yet. Where `--tls-curve-preferences` of the API server (Kubernetes 1.36 and newer) limits the key exchange, it must allow X25519, P-256 or P-384.

### Windows nodes

Windows nodes are untested. The controller manifests select Linux nodes on amd64 or arm64. Verify platform support for every workload image separately.
