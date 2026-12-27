## What it talks to

- the API server of its own cluster;
- the registries of the images of followed apps, their token services, and the hosts those registries redirect to;
- your webhook, if you set one;
- the pods of the witnesses of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups), only while that group is being updated: a TCP connection that sends nothing, and a lookup of the name of the API service.

Nothing else: there is no telemetry and no download at run time. It looks for a new version of itself only when you gave its own Deployment a moving tag: then its image is followed like that of every other app.

**A registry sees** what it also sees when your nodes pull: your address and the image name, and your account if you gave one. It also sees the name and version of this program, in the `User-Agent` header.

**The webhook gets** the names of apps, namespaces and images, so choose a receiver you trust. An image name has the host name or IP address of its registry in it, also of a private one. Names and addresses of nodes are not sent, and pod names only in a message about a pull that failed or about a pod that runs another image than the new one.

**DNS**: the names of public registries, and of a webhook with `https` unless its name ends with `.svc`, are looked up as they are. Only when that gives no answer are the `hostAliases` of the pod and the search domains of your network used, which pods otherwise try first.

## What can reach it

Nothing, by default. The manifest has no Service and names no port. The listener for the probes and the metrics is bound to the loopback address of its own pod, and a NetworkPolicy refuses every incoming connection. The controller only makes connections itself.

The listener has no login. When you open it with `WATCHTOWER_LISTEN`, the NetworkPolicy of the manifest keeps others away, and that needs a network plugin that enforces it. Without one, a pod in your cluster can read the metrics. One that keeps the port busy makes the liveness probe fail, so the controller is restarted about every 10 minutes. Each restart looks at everything again at once and forgets which updates were running.

## What it stores

The state annotation on each followed app holds image names, digests, times and codes. The pod template gets the time of the restart. No digest is written into the image field, except when a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) goes back after a failed update. The program writes no file and has no volume and no database. Credentials, tokens and the key for the pull containers are only in memory.

## What it puts into your pods

Before it restarts an app, the controller adds pull containers to pods of that app. For a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) they go into pods of its members: on a node where one member has no pod, a pod of another member pulls its image. A pull container is an [ephemeral container](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/) with the name `watchtower-pull-...`. It exists so that the node pulls an image, and for nothing else. There are two kinds:

| Kind | Image | Pull policy | Used for |
| --- | --- | --- | --- |
| By digest | The image of the app with the digest of the new image behind it, such as `nginx:latest@sha256:4f3c...`. The node gets exactly the image that the controller looked at, and no tag moves. | `IfNotPresent` | Every app. |
| By tag | The image field of the app as it is, such as `nginx:latest`. The node asks the registry what the tag names and moves its own tag to that. | `Always` | Apps with `imagePullPolicy: IfNotPresent`, when the first kind is done on every node. |

- **Nothing of the image runs.** The command of a pull container is a path below `/proc`, such as `/proc/watchtower-k8s-only-pulls-this-image/...`. The container runtime mounts its own `/proc` over whatever the image has there, so no image can hold a program at that path, and the start fails after the pull. The last part of the path is a code that only the running controller can compute, with a key of 32 random bytes that it makes at its start. So somebody who builds an image cannot know the path, unless they can also read the pods of that namespace, where it is written. The `/proc` of the runtime stands against them as well, and a pull by digest has the digest in its path, which no image can hold of itself. A pull of a tag takes what the tag names at that moment, as a pod with `Always` does. A Windows node has no such `/proc`: pods there should say `spec.os.name: windows`, which keeps the pull container out. When the system gives no random bytes, the controller stops at its start with exit code 1 and the error `random numbers: the system gives none`.
- **It gets nothing of the pod.** No volumes, no variables and no rights. It is set to run as user 65532 without capabilities and with a read-only root file system, so it passes the `restricted` Pod Security level.
- **The node pulls it like the other images of the pod**, with the pull secrets of the pod. The controller does not see them. In a group that is the pod that carries the pull, which can be a pod of another member.
- **A pull by tag brings what the registry gives the node at that moment.** The controller asks the registry right before, and afterwards reads from the pull container which image the node got. When that is another one, nothing is restarted: the app is held with `NodeTag`, or the newer image starts its own cooldown when the tag has moved on. But the tag on that node is moved by then, and a container that restarts by itself there starts that image.
- **It stays listed in the pod**, as failed to start, until the pod is replaced: Kubernetes cannot remove an ephemeral container. A pull by tag that is not finished keeps trying and brings what the tag names then. Deleting the pod ends it.

To have no pull containers, set `--pull-first=false` and take the right on ephemeral containers away, as [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) describes. Apps with `Always` are then updated without a pull before the restart, and apps with `IfNotPresent` are not updated (`PullNeeded`).

## What others can do with it

Its [rights](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) are few, but the right to patch is strong: read there [what `patch` means](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#what-patch-means) before you give anybody access to the namespace `watchtower-k8s`. Someone with rights in one other namespace can do this:

- They can opt their own apps in and out, and set their cooldown. They cannot make the controller update an app in another namespace, and they cannot take the turn of another namespace. While an update of theirs runs, an update elsewhere waits for it, at most four times `--rollout-timeout` (which counts as 10 minutes when it is set lower): raise `--max-rollouts` if that matters. One thing is shared: the pull limit that a registry gives to images without an account. Many new images in one namespace can use up the part of the controller, and the others then wait (`Budget`).
- They choose the image names, so they can make the controller ask a public registry about a tag. They cannot make it reach a private address or the service address of the API server, unless you opened that registry yourself. A node or an API server with a public address can be asked like every other public host, but only over HTTPS. One namespace can use at most 10 minutes of registry time in a run.
- With `IfNotPresent` the tag belongs to the node and not to the app. An update of their app moves it on the nodes of that app. A pod of another app with the same image and tag that starts there later gets the new image too, also in another namespace and whatever the cooldown of that app is. They can do the same without the controller, with any pod of their own that pulls that tag on the node. A digest behind the tag is safe from it: see [two apps with the same image and tag](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#two-apps-with-the-same-image-and-tag).
- With `--pull-secrets`, only Secrets of their own namespace that you named are used, and only for their apps.
- With `--auth-file`, the credentials are used for every followed app that names that registry. The owner of an app can so learn the digest of a private tag that these credentials can read. They never see the credential, and they do not get the image. Use pull secrets if this matters to you.

## The image

It holds one static file and nothing else: no shell, no package manager, no operating system. It is about 2 MB. The program itself is written entirely in Rust, without `unsafe` code. Three parts below it are not all Rust: the encryption library `ring` is partly C and assembly, and every static Rust program on Linux has the C library musl and the small unwinder of LLVM in it. It runs as user 65532 with a read-only root file system, without capabilities, and in a namespace with the `restricted` Pod Security level.

The tag `X.Y.Z` is one release, `X.Y` moves with its patch releases, and `latest` is the newest release. The manifests of a release name the image by its version and digest, so an install from them never changes by itself. With a moving tag in its own Deployment the controller follows its own image like that of any other app: read first [what that costs](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-itself).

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

- Signatures of the images you follow are not checked. The cooldown gives time, but whoever can push to the tag decides what you run. That also holds for the controller itself when you give it a moving tag. If you need signed images, check them at admission, for example with Kyverno or the Sigstore policy controller. Both also write a digest into the image field, and an app with a digest in its image field is no longer followed (`DigestPinned`). In Kyverno, `mutateDigest: false` prevents that.
- On networks with NAT64, only the well-known prefix `64:ff9b::/96` is recognised. With a prefix of your own, private IPv4 addresses behind it look public to the controller. Limit its outgoing traffic with a network policy there.
- Global IPv6 addresses count as public, also when your own pods or Services have them. In such a cluster the address check does not separate inside from outside: limit the outgoing traffic of the controller with a network policy, and keep a CA that signs internal services out of `--ca-file`.
- One namespace cannot use up the memory of the controller. Of more than 4,096 followed containers in one namespace it does not remember which image it rolled out last. For the apps above that number it decides as after its own restart, which matters after `kubectl rollout undo`: see [going back to the old version](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version).
- Very large objects are not followed, and this is not reported: a workload with more than 64 containers, with more than 64 KiB of names, images and own annotations, or with a state annotation above 256 KiB.

Report a vulnerability in private, as [SECURITY.md](https://github.com/Paulus1337/Watchtower-K8s/blob/main/SECURITY.md) describes, never in a public issue.
