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
The pod template records the restart time and the selected digest in each updated image field. The digest tells Kubernetes which image to start, including after rollback.

The controller needs no database or persistent volume. Kubernetes mounts the ServiceAccount token in its pod. You can also mount credentials as files. Watchtower keeps its own copies of credentials and tokens in memory.

## What it runs on your nodes

Watchtower runs in a single controller container. It asks Kubernetes to update the template of an existing workload. It creates no helper pods or pull DaemonSets. The kubelet pulls the selected image when Kubernetes starts a workload pod.

## What it puts into your pods

The controller does not patch running pods or inject ephemeral containers. It changes image fields in the workload template. A native digest pin keeps Kubernetes on the selected content even when the supplier moves a tag. The [optional StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery) permission allows a separate eviction request for a named pod after a failed rollout.

Older templates can carry `watchtower-k8s/approved`. On Kubernetes 1.36 or newer a [compatibility policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) can apply these records to new pods. Updated image fields work without that policy.

## Signatures of your images

Watchtower does not verify signatures itself. Before an update it submits the proposed workload patch with its digest as a server-side dry run. Kubernetes still authorizes the real patch. Enforce your signature policy on workload changes and new pods. Passing the preview alone cannot guarantee an image is signed.

- With CronJobs enabled, check admission on `batch/v1` CronJobs as well as Jobs and pods. The preview checks the
  CronJob template. The API server applies separate admission rules when Kubernetes later creates a Job and its pods.
- Verify that your policy covers the Deployment, StatefulSet or DaemonSet itself. A rule that only checks new pods
  can stop those pods after the restart has begun. Test the effective rules for your policy engine and version.
- A policy that writes a digest into the workload image field can stop tag tracking for that container
  (`DigestPinned`). Check the mutation settings of your policy engine.
- With `--dry-run` or while an app is only reported, this question is skipped. A one-time [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) request can update an entire monitored group or retry a rolled-back image. It still goes through admission. Restrict who can patch the workloads and their state.

## What others can do with it

Its [rights](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) are few, but the right to patch is strong: read there [what `patch` means](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#what-patch-means) before you give anybody access to the namespace `watchtower-k8s`. Someone with rights in one other namespace can do this:

- They can opt their own apps in and out, and set their cooldown. They cannot make the controller update an app in another namespace, and they cannot take the turn of another namespace. While an update of theirs runs, an update elsewhere waits for it, at most four times `--rollout-timeout` (which counts as 10 minutes when it is set lower): raise `--max-rollouts` if that matters. One thing is shared: the pull limit that a registry gives to images without an account. Many new images in one namespace can use up the part of the controller, and the others then wait (`Budget`).
- They choose the image names, so they can make the controller ask a public registry about a tag. They cannot make it reach a private address or the service address of the API server, unless you opened that registry yourself. A node or an API server with a public address can be asked like every other public host, but only over HTTPS. One namespace can use at most 10 minutes of registry time in a run.
- Two apps can share a cached image for an unpinned tag. A digest in each updated image field fixes the version even on another node. See [shared tags][shared].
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
- Watchtower skips workloads with more than 64 containers or more than 64 KiB of names, selectors, images, pull policies and tracked settings. When Kubernetes returns a usable identity, discovery counts the workload and reports a skipped update for a selected workload. Kubernetes separately limits the size of all annotations, including saved state.

Report a vulnerability in private, as [SECURITY.md](https://github.com/Paulus1337/Watchtower-K8s/blob/main/SECURITY.md) describes, never in a public issue.
