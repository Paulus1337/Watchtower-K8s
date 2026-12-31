## What it talks to

- the API server of its own cluster;
- the registries of the images of followed apps, their token services, and the hosts those registries redirect to;
- the OTLP endpoints you explicitly set for logs, metrics and traces. Logs and traces can include app names, namespaces, private image names, versions and operational errors. All three signals can include the cluster name. Choose a trusted receiver and use HTTPS for sensitive data. The endpoints are off by default.
- your webhook, if you set one (its messages name apps, namespaces and images, and the name of the cluster when you set one or Cluster API wrote one on the nodes);
- the pods of the witnesses of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups), only while that group is being updated: a TCP connection that sends nothing, and a lookup of the name of the API service.

With [a proxy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy) that you set, it reaches registries, the webhook and configured OTLP endpoints through that proxy, and never the API server.

There is no automatic telemetry. No program or trust root is downloaded at run time. It looks for a new version of itself only when you gave its own Deployment a moving tag: then its image is followed like that of every other app.

**A registry sees** what it also sees when your nodes pull: your address and the image name, and your account if you gave one. It also sees the name and version of this program, in the `User-Agent` header.

**The webhook gets** the names of apps, namespaces and images, and the link to its source that an image names, so choose a receiver you trust. An image name has the host name or IP address of its registry in it, also of a private one. Names and addresses of nodes are not sent, and pod names only in a message about a pull that failed or about a pod that runs another image than the new one.

**DNS**: the names of public registries, and of webhook and OTLP endpoints with `https` unless its name ends with `.svc`, are looked up as they are. Only when that gives no answer are the `hostAliases` of the pod and the search domains of your network used, which pods otherwise try first.

## What can reach it

The controller opens no TCP or UDP port. The manifests include no Service. A NetworkPolicy denies ingress when the network plugin enforces it. The controller initiates its API, registry, webhook, group witness and OTLP connections.

The exec probes use a Linux abstract Unix socket in the pod network namespace. A container sharing that namespace can query liveness and readiness. The reply contains only those two health bits. Keep the controller in a dedicated pod without host networking.

## What it stores

The workload annotation `watchtower-k8s/state` holds image names, digests, times, status codes and pending requests.
The pod template records the restart time and, with the working policy for `IfNotPresent`, the approved digest.
A rollback can add a digest to the image field when the annotation cannot hold the old image.

The controller needs no database or persistent volume. Kubernetes mounts the service account token in the controller
pod. You can also mount credentials as files. Watchtower keeps its own copies of credentials, tokens and the random
key for pull containers in memory.

## What it runs on your nodes

On Kubernetes 1.36 and newer, for apps with `Always` 1.35 (new in 0.4), the nodes pull a new image through a DaemonSet `watchtower-pull-...` in the namespace `watchtower-k8s`, and in most updates nothing is added to your pods. The DaemonSet is deleted as soon as the update goes on.

- Its pods run the controller image with `--probe=hold`, which only waits. They run as user 65532 with a read-only
  root file system, no host network and no mounted service account token. The pull NetworkPolicy denies ingress and
  egress when the cluster network plugin enforces it and no other policy allows the traffic.
- The image of your app is there as a [read-only volume](https://kubernetes.io/docs/tasks/configure-pod-container/image-volumes/), by its digest, so nothing of it runs. For an app with `IfNotPresent` its tag is refreshed in the same way.
- They go to the nodes that the app may use, with the node selector, node affinity and tolerations of the app.
- The owner of an app decides with the app which image is pulled on which nodes, as with every pod of their own.

## What it puts into your pods

Where that DaemonSet does not work, or did not bring the image to a node that runs the app, the controller adds pull containers to pods of that app before it restarts it. For a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) they go into pods of its members: on a node where one member has no pod, a pod of another member pulls its image. A pull container is an [ephemeral container](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/) with the name `watchtower-pull-...`. It exists so that the node pulls an image, and for nothing else. There are two kinds:

| Kind | Image | Pull policy | Used for |
| --- | --- | --- | --- |
| By digest | The image of the app with the digest of the new image behind it, such as `nginx:latest@sha256:4f3c...`. The node gets exactly the image that the controller looked at, and no tag moves. | `IfNotPresent` | Every app. |
| By tag | The image field of the app as it is, such as `nginx:latest`. The node asks the registry what the tag names and moves its own tag to that. | `Always` | Apps with `imagePullPolicy: IfNotPresent` where [the admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) does not work, when the first kind is done on every node. |

- **Nothing of the image runs.** The command of a pull container is a path below `/proc`, such as `/proc/watchtower-k8s-only-pulls-this-image/...`. The container runtime mounts its own `/proc` over whatever the image has there, so no image can hold a program at that path, and the start fails after the pull. The last part of the path is a code that only the running controller can compute, with a key of 32 random bytes that it makes at its start. So somebody who builds an image cannot know the path, unless they can also read the pods of that namespace, where it is written. The `/proc` of the runtime stands against them as well, and a pull by digest has the digest in its path, which no image can hold of itself. A pull of a tag takes what the tag names at that moment, as a pod with `Always` does. A Windows node has no such `/proc`: pods there should say `spec.os.name: windows`, which keeps the pull container out. When the system gives no random bytes, the controller stops at its start with exit code 1 and the error `random numbers: the system gives none`.
- **It gets nothing of the pod.** No volumes, no variables and no rights. It is set to run without capabilities and with a read-only root file system, so it passes the `restricted` Pod Security level. Its user is the one that all containers of the pod share, and 65532 when they share none or run as root: a user of its own could change who owns the next service account token that the kubelet writes for the pod.
- **The node pulls it with the pod's credentials.** The controller sees the names of the pull secrets. It needs
  separate permission and `--pull-secrets` to read their contents for registry checks. In a group, a pod of another
  member can carry the pull.
- **A pull by tag brings what the registry gives the node at that moment.** The controller asks the registry right before, and afterwards reads from the pull container which image the node got. When that is another one, nothing is restarted: the app is held with `NodeTag`, or the newer image starts its own cooldown when the tag has moved on. But the tag on that node is moved by then, and a container that restarts by itself there starts that image.
- **It stays listed in the pod**, as failed to start, until the pod is replaced: Kubernetes cannot remove an ephemeral container. A pull by tag that is not finished keeps trying and brings what the tag names then. Deleting the pod ends it; before Kubernetes 1.38 a pull that runs at that moment is still finished first.

To have no pull containers, set `--pull-first=false` and take the right on ephemeral containers away, as [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) describes. Apps with `Always` are then updated without a pull before the restart, and so are apps with `IfNotPresent` where the admission policy works. Elsewhere apps with `IfNotPresent` are not updated (`PullNeeded`).

## Signatures of your images

The controller does not verify signatures itself. In 0.4 it submits a dry run of the workload patch with the
new digest. A recognized admission denial stops the update before the pull. Other refusals, such as a generic
HTTP 403 on a dry run, can fall through to later checks. Enforce your signature policy on actual changes and
new pods. The dry run alone cannot guarantee that an image is signed.

- With `--pull-first` and an eligible running pod, Watchtower also previews the pull container. A native Kubernetes
  image policy or Pod Security refusal postpones the update. A webhook that refuses only the trial container does
  not stop the update by itself. A long pod name may be omitted from the log to keep the reason visible.
- Without such a policy nothing changes, and there is nothing to set.
- Verify that your policy covers the Deployment, StatefulSet or DaemonSet itself. A rule that only checks new pods
  can stop those pods after the restart has begun. Test the effective rules for your policy engine and version.
- A policy that writes a digest into the workload image field can stop tag tracking for that container
  (`DigestPinned`). Check the mutation settings of your policy engine.
- With `--dry-run` or while an app is only reported, this question is skipped. A one-time [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) request can update an entire monitored group or retry a rolled-back image. It still goes through admission. Restrict who can patch the workloads and their state.

## What others can do with it

Its [rights](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) are few, but the right to patch is strong: read there [what `patch` means](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#what-patch-means) before you give anybody access to the namespace `watchtower-k8s`. Someone with rights in one other namespace can do this:

- They can opt their own apps in and out, and set their cooldown. They cannot make the controller update an app in another namespace, and they cannot take the turn of another namespace. While an update of theirs runs, an update elsewhere waits for it, at most four times `--rollout-timeout` (which counts as 10 minutes when it is set lower): raise `--max-rollouts` if that matters. One thing is shared: the pull limit that a registry gives to images without an account. Many new images in one namespace can use up the part of the controller, and the others then wait (`Budget`).
- They choose the image names, so they can make the controller ask a public registry about a tag. They cannot make it reach a private address or the service address of the API server, unless you opened that registry yourself. A node or an API server with a public address can be asked like every other public host, but only over HTTPS. One namespace can use at most 10 minutes of registry time in a run.
- With `IfNotPresent` the node shares a cached tag across namespaces. A pull can change what another app starts
  later, regardless of its cooldown. A digest in the image field fixes the version. On Kubernetes 1.36 or newer,
  `watchtower-k8s/approved` also fixes the version when the admission policy applies it to the new pod.
  See [shared tags][shared].
- With `--pull-secrets`, only Secrets of their own namespace that you named are used, and only for their apps.
- With `--auth-file` or `WATCHTOWER_AUTH`, the credentials are used for every followed app that names that registry. The owner of an app can so learn the digest of a private tag that these credentials can read. They never see the credential, and they do not get the image. Use pull secrets if this matters to you.

[shared]: https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#two-apps-with-the-same-image-and-tag

## The image

The image contains a single static binary without a shell or package manager. Watchtower's Rust code forbids
`unsafe`. The binary also links native code, including parts of `ring` and musl. The manifests run it as user
65532 with a read-only root file system and no capabilities in a namespace with restricted Pod Security.

The tag `X.Y.Z` is one release, `X.Y` moves with its patch releases, and `latest` is the newest release. `dev` is the newest [prerelease](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#try-a-prerelease), or the newest release when that is newer. The manifests of a release name the image by its version and digest, so an install from them never changes by itself. With a moving tag in its own Deployment the controller follows its own image like that of any other app: read first [what that costs](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-itself).

The same images, with the same digests, are on Docker Hub as `docker.io/paulus1337/watchtower-k8s`. Every release has two manifests that name them there, `install-dockerhub.yaml` and `install-namespaced-dockerhub.yaml`. The signature, the build provenance and the SBOM are on ghcr.io only.

## Verify a release before you install it

Each image is signed by the release workflow of this repository, without a long-lived key. You need cosign 3 and the GitHub CLI:

```sh
VERSION=0.3.0
curl -fsSLO "https://github.com/Paulus1337/Watchtower-K8s/releases/download/v$VERSION/install.yaml"
IMAGE="$(sed -n 's/^ *image: //p' install.yaml)"

cosign verify "$IMAGE" --annotations="version=$VERSION" \
  --certificate-identity="https://github.com/Paulus1337/Watchtower-K8s/.github/workflows/release.yml@refs/heads/main" \
  --certificate-oidc-issuer=https://token.actions.githubusercontent.com

gh attestation verify "oci://$IMAGE" --repo Paulus1337/Watchtower-K8s \
  --signer-workflow Paulus1337/Watchtower-K8s/.github/workflows/release.yml --source-ref refs/heads/main
```

The first command checks the signature and the version in it, the second the build provenance. With `--predicate-type https://cyclonedx.org/bom` the second one checks the list of components (SBOM). That list also names crates that only help to build and are not in the program, such as `cc`, `shlex` and `find-msvc-tools`.

The manifests for Docker Hub name the same digest. To check one of them, verify the image of `install.yaml` as above and compare the `sha256:...` in both files.

## Limits you should know

- Without [an admission policy that checks signatures](#signatures-of-your-images), whoever can push to a tag decides what you run. The cooldown only gives time. That also holds for the controller itself when you give it a moving tag.
- The [version in a message](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#versions-in-messages) is what the image says of itself. Only the digest is certain.
- With a proxy, the proxy looks up the names of the registries. The controller still refuses private addresses that an image name has in it, but it cannot see that a name leads to one. Let the proxy refuse such targets.
- On networks with NAT64, only the well-known prefix `64:ff9b::/96` is recognised. With a prefix of your own, private IPv4 addresses behind it look public to the controller. Limit its outgoing traffic with a network policy there.
- Global IPv6 addresses count as public, also when your own pods or Services have them. In such a cluster the address check does not separate inside from outside: limit the outgoing traffic of the controller with a network policy, and keep a CA that signs internal services out of `--ca-file` and `WATCHTOWER_CA`.
- In each namespace, the controller remembers the last rollout of up to 4,096 followed containers in memory.
  Beyond that it decides as after a restart. This matters after `kubectl rollout undo`. See
  [going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version).
- Nothing of Watchtower-K8s has a limit for CPU or memory (new in 0.4). Its own bounds keep it small, but only a limit that you set is enforced by Kubernetes: see [CPU and memory](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#cpu-and-memory).
- Very large objects are not followed, and this is not reported: a workload with more than 64 containers, with more than 64 KiB of names, images and own annotations, or with a state annotation above 256 KiB.

Report a vulnerability in private, as [SECURITY.md](https://github.com/Paulus1337/Watchtower-K8s/blob/main/SECURITY.md) describes, never in a public issue.
