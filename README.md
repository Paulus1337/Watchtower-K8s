<p align="center">
  <img src="https://raw.githubusercontent.com/Paulus1337/Watchtower-K8s/main/logo.svg" alt="Watchtower-K8s logo" width="160">
</p>

<h1 align="center">Watchtower-K8s</h1>

<p align="center">
  <strong>Keeps the apps in your Kubernetes cluster up to date</strong><br>
  One manifest, one small container, written in Rust, with few rights and no open port. No settings, no database and no Git repository needed.
</p>

<p align="center">
  <a href="https://github.com/Paulus1337/Watchtower-K8s/releases"><img src="https://img.shields.io/github/v/release/Paulus1337/Watchtower-K8s?style=flat-square" alt="Release"></a>
  <a href="https://github.com/Paulus1337/Watchtower-K8s/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Paulus1337/Watchtower-K8s/ci.yml?branch=main&style=flat-square&label=CI" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Paulus1337/Watchtower-K8s?style=flat-square" alt="License: MIT"></a>
</p>

Tags such as `latest`, `stable`, `main` or `16` move: the publisher pushes a new image and the tag points to it, but your pods keep running the old one. Watchtower-K8s asks the registries every hour which image the tags of your apps point to now. When an image is new, it pulls it on your nodes first, then replaces the pods with a normal Kubernetes rollout, and checks that the app really comes up again. Your manifests keep their plain tags and the pull policy that you choose, `IfNotPresent` or `Always`. Restarts by hand are no longer needed.

It is made for small and home clusters.

> [!IMPORTANT]
> **Unofficial open-source hobby project.** Watchtower-K8s is not affiliated with, endorsed by or derived from the archived [containrrr/watchtower](https://github.com/containrrr/watchtower) or the maintained watchtower, [nicholas-fedor/watchtower](https://github.com/nicholas-fedor/watchtower), a fork that continues it. It uses no code, text or artwork of either. The logo is a new drawing that refers to the lighthouse of watchtower and the wheel of Kubernetes; it is no official logo of either, and Kubernetes is a registered trademark of The Linux Foundation. It is also not related to other projects with a similar name, such as kube-watchtower. Watchtower itself is for Docker, and for production it advises Kubernetes with GitOps, which this project is not. Please do not contact those projects about Watchtower-K8s; use the [issue tracker](https://github.com/Paulus1337/Watchtower-K8s/issues) instead.

**Contents**: [What it does](#what-it-does-and-what-it-never-does) | [Quick start](#quick-start) | [Which apps are updated](#which-apps-are-updated) | [How an update goes](#how-an-update-goes) | [Going back](#going-back-to-the-old-version) | [Why was my app not updated](#why-was-my-app-not-updated) | [Settings](#settings) | [Registries](#registries) | [What you see](#what-you-see) | [Install variants and rights](#install-variants-and-rights) | [Security and privacy](#security-and-privacy) | [kubectl apply, Helm and GitOps](#kubectl-apply-helm-and-gitops) | [Coming from watchtower](#coming-from-watchtower) | [Limits and questions](#limits-and-questions) | [Uninstall](#uninstall)

## What it does and what it never does

It does:

- **Find your apps by itself.** Every Deployment and DaemonSet is followed, with all its containers and init containers. You opt out what you do not want.
- **Follow any tag**: `latest`, `stable`, `edge`, `main`, `dev`, `unstable`, `16` or any other name, with both pull policies.
- **Wait a day.** A new image is used 24 hours after it was first seen, so that a publisher has time to withdraw a broken one.
- **Pull before it restarts.** The new image is brought to the nodes while your app keeps running. When it cannot be pulled, nothing is restarted.
- **Go one app at a time**, check that every pod that ran before runs again, and leave the other apps of a namespace alone when an update there went wrong.
- **Tell you** in Kubernetes Events, in its log, in metrics and, if you want, through a webhook. When an update fails, the message has the command that goes back.

It never:

- picks another tag: `1.27` stays `1.27`, also when `1.28` exists;
- updates a StatefulSet, often a database, unless you ask for it. New images are only reported;
- touches the core apps in `kube-system`, `kube-public` and `kube-node-lease`, unless you ask for it with `--system-namespaces` or name them in `--namespaces`;
- updates itself: its own Deployment says `enable: "false"`;
- goes back by itself, or fights you when you go back;
- opens a port that another pod can reach, unless you ask for it: it only makes connections itself;
- keeps a database, writes a file, reads your Secrets (unless you allow it by name) or sends anything about you anywhere.

## Quick start

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

That is all. The manifest creates the namespace `watchtower-k8s` with one small pod in it, and rights that are explained in [Install variants and rights](#install-variants-and-rights); read it before you apply it. The first run starts at once, and the first update comes after 24 hours at the earliest.

See what it found:

```sh
kubectl logs -n watchtower-k8s deployment/watchtower-k8s
kubectl get events -A --field-selector reason=UpdateAvailable
```

**Only report, update nothing**: with this it reports new images and never updates an app. It still writes its state annotation on the apps. `WATCHTOWER_DRY_RUN=true` instead changes nothing in the cluster and only writes the log.

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_MONITOR_ONLY=true
```

**Leave one app alone**, here the Deployment `web` in the namespace `default`:

```sh
kubectl annotate deployment web -n default watchtower-k8s/enable=false
```

Do this within the first day for a database that runs as a Deployment, and for every app that you want to back up before an update. Only StatefulSets are left alone by themselves. A tag such as `latest` also moves to the next major version, and going back to the old image does not bring old data back.

**Try it at once** with an app that you can miss for a moment. Without a cooldown it is updated in the next run, and a restart of the controller starts a run:

```sh
kubectl annotate deployment web -n default watchtower-k8s/cooldown=0
kubectl rollout restart deployment/watchtower-k8s -n watchtower-k8s
```

When its pods run the newest image already, nothing happens. Go back to the default with `kubectl annotate deployment web -n default watchtower-k8s/cooldown-`.

**Update Watchtower-K8s itself** by applying the manifest of the next release. Settings made with `kubectl set env` survive that.

**What you need**: Kubernetes 1.25 or newer, a Linux node with an amd64 or arm64 CPU, and a way from that node to your registries (there is no proxy support, see [Limits](#limits-and-questions)). OpenShift is not tested: by default it refuses the fixed user of this manifest.

## Which apps are updated

The name of the tag does not matter: `latest`, `stable`, `edge`, `main`, `dev`, `unstable`, `16`, `1.27` and every other name are followed in the same way, and an image without a tag is `latest`. The pull policy is your choice. The controller works with both and never changes it.

| App | What happens with a new image |
| --- | --- |
| Deployment or DaemonSet with `imagePullPolicy: IfNotPresent` | The digest of the new image is written behind the tag, in the cluster only, for example `nginx:latest@sha256:4f3c...`. Without it a node would start the old image again that it already has. The tag stays the one that is followed. |
| Deployment or DaemonSet with `imagePullPolicy: Always` | Its pods are replaced, as after `kubectl rollout restart`. The image field stays as it is. |
| StatefulSet | It is only reported, because many are databases that want a backup first. `watchtower-k8s/enable: "true"` has it updated as well. Make your backup before you set that: a new image that was reported more than a day ago is used in the next run. |
| DNS server (a container port 53) with `imagePullPolicy: Always` | It is only reported: a node that uses this DNS server cannot pull anything while it restarts. With `IfNotPresent` it is updated like every other app, because the image is pulled first and is then on the nodes that run it now, up to 8 of them. Where that pull is not possible (`--pull-first=false`, or the cluster refuses it), it is only reported as well. With the strategy `Recreate` it may start on another node, and that one cannot pull the image while the DNS server is down: bind it to its node, or set `watchtower-k8s/monitor-only: "true"`. Set that as well for a DNS server on more than 8 nodes. |
| `imagePullPolicy: Never`, an image that you pinned by digest yourself, a workload that belongs to an operator | It is left alone. |
| Jobs, CronJobs, single pods, custom resources | They are not followed. |

When your manifest has no pull policy, Kubernetes fills in `Always` for `latest` and for no tag, and `IfNotPresent` for every other tag. Which one suits an app is in [Limits and questions](#limits-and-questions).

Annotations on the workload change this per app, flags of the controller for all apps: see [Settings](#settings).

## How an update goes

1. **Look.** Every image has a digest, a fingerprint of its content. Once an hour the controller asks the registry for the digest behind the tag of each container. Nothing is downloaded for that. Many tags point to a list with one image per platform; only the images for the platforms of your nodes count, so a change for another CPU updates nothing.
2. **Wait.** A new image gives the Event `UpdateAvailable` and waits for the cooldown of 24 hours. The clock starts when the controller first sees the image, not at a date that the image claims. If the tag moves on meanwhile, the newer image starts its own wait. A tag that moves all the time does not hold an app up for longer than three cooldowns, unless something else stops the update meanwhile or another container of the app still has to wait. If the tag moves back, nothing happens. There is one exception to the wait: when no pod of an app has been ready for a minute and the registry no longer has the image that the app is pinned to, the image behind the tag is used at once, because the app cannot start without it, unless that is the image you went back from. When the tag has the same content under a new digest, one pod that cannot start is enough for that.
3. **Pull.** The controller adds a short-lived [ephemeral container](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/) named `watchtower-pull-...` with the new image to the pods of the app, at most 8 of them. Its only purpose is that the node pulls the image; the program in it is never started, and it gets no rights, no volumes and no secrets. The app keeps running. A node also gets the images of the other followed containers when the new pod needs one that it does not have. When a node cannot pull an image within 30 minutes, nothing is restarted, you get `UpdateFailed`, and the update is tried again after a day. An app that has had no ready pod for a minute has nothing to lose, so it goes on without this step. So does an app for which your cluster refuses the pull container, because of a missing right or an admission policy: the log then says `pull refused`, and DNS servers are only reported.
4. **Replace.** All new images of the app go out in one rollout, so its containers wait for each other. Kubernetes replaces the pods in the way the app prescribes, with its own strategy and probes. With `Always` new pods get whatever the tag points to at that moment. So the controller asks the registry once more right before it: if a tag moved on during the pull, nothing is replaced and the newer image starts its own wait, and without an answer it waits. And when the image of a container with `Always` cannot be read or pulled, or has no variant for your nodes, the other containers of the app wait as well, because every new pod needs that image too.
5. **Check.** `Updated` comes when the rollout is finished and at least as many pods as before have been ready for a minute. If that does not happen in 30 minutes (2 minutes per pod for apps with more than 15 pods, at most 6 hours), or when Kubernetes gives up earlier, you get `UpdateFailed`.

Only one app is updated at a time (`--max-rollouts`). After a restart of the controller, an update that was already under way is followed but no longer counted, so another app can start next to it. An app that was short of pods before, for example because a node is away, is updated all the same and has to be as good as before, not better.

**When an update fails**, the controller does not go back by itself, because only you know whether the new version has touched its data. Kubernetes keeps the old pods as far as the strategy of the app allows. The message has the command that goes back. As long as fewer pods run than before, and for at most a day, the other apps of that namespace are not updated. The failed image is not tried again; the next new one is, after its own cooldown.

**What it remembers** is one annotation on each app, `watchtower-k8s/state`: digests, times and codes. So there is no database and no volume, waiting times and failed updates survive a restart, and the memory goes away together with the app.

## Going back to the old version

Use the command of the `UpdateFailed` message. It looks like this:

```sh
kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...
```

The old digest is also in the state annotation (`previous`) and, as `old`, in the `UpdateAvailable` line of the log. For a StatefulSet, delete the pods that do not come up afterwards. Kubernetes does not replace them by itself, also not when the next new image would repair the app.

For apps with `IfNotPresent`, `kubectl rollout undo` works as well, and after a **failed** update so does applying your own manifest again (`kubectl apply`, `helm rollback`), as long as the node still has the older image under the tag. With `Always` these two do not help: the image field has the same tag as before, so every new pod pulls the new image again. There is one exception: when a failed update of a Deployment has left its old pods running, `kubectl rollout undo` removes the new pods and keeps the old ones, until one of them is replaced.

The controller sees that you went back, reports `RolledBack` and leaves the app on the old version **until the next new image** of that tag, which is then used as usual. The image that did not suit you is not rolled out again, unless the tag goes back to it after a newer image was rolled out. It can also come back in two rare cases, both only when the controller was restarted in between or runs with `--run-once`: when you changed the app more than once or went back over several versions since its last look, and with `Always` when the tag named another image for a while. When an app with `Always` keeps its old pods that way, its other containers wait as well, because every new pod would get the image that you went back from. A later `kubectl apply`, `helm upgrade` or GitOps sync, however, puts the plain tag back. With `Always` new pods then pull that image again, and with `IfNotPresent` a node that has no older image under the tag does so too: write the old digest in your own manifest as well, until there is a newer image. To stay on the old version for longer, add `watchtower-k8s/enable: "false"`. Do that after going back: `kubectl rollout undo` also puts the annotations of the older revision back.

## Why was my app not updated

The state annotation of the app has a status and often a reason per container:

```sh
kubectl get deployment web -n default -o jsonpath='{.metadata.annotations.watchtower-k8s/state}'
```

| Status | Meaning |
| --- | --- |
| `current` | It runs the newest image of its tag, or the version you went back to (`RolledBack`). Pods that took the new image by themselves, for example after `kubectl rollout restart`, count as well. |
| `pending` | A new image was found and waits. The reason says for what. |
| `available` | A new image was found, but this app is only reported. |
| `held` | This container is not updated until something is corrected, or with `RolledBack` until the next new image. The reason says what. |
| `pulling` | The new image is being pulled on the nodes. Nothing was restarted yet. |
| `rolling` | The pods are being replaced. |
| `failed` | The update failed. Look at the new pods. It changes when the rollout finishes after all, or with the next new image. |
| `unverified` | The rollout finished, but no pod reported the new image, or somebody else changed the app meanwhile. |

No state annotation at all means one of these: the app is not followed or is in an excluded namespace, no pod of it has started yet, the first check could not be completed (see the log), or the controller runs with `--dry-run`.

Problems are also Events of the app, with the reason `Skipped`, a code and what to do. A Warning is given once and comes again only when the codes change.

| Reason or code | Meaning | What to do |
| --- | --- | --- |
| `Cooldown` | The new image is not old enough yet, the `UpdateAvailable` message has the time. Or it waits for another container of the app, because all go out together. | Wait, or set a shorter `watchtower-k8s/cooldown`. |
| `RolloutLimit` | Another app is being updated. | Wait, or raise `--max-rollouts`. |
| `Retry` | This image could not be pulled, or the cluster refused the update. | Look at the `UpdateFailed` message. It comes once for each image. The image is tried again every day; when that fails again, only the log says so, with `--log-level=debug`. |
| `Repair` | The image field was put back, for example by `kubectl apply`, or a pod started an older image that its node still had under the tag. The digest is written behind the tag (again). | Nothing, or see [kubectl apply, Helm and GitOps](#kubectl-apply-helm-and-gitops). |
| `RolledBack` | You put an earlier version back. | Nothing. The next new image is used again. When the status is `held`, the other containers of the app wait for it too. If the registry no longer has the old image and the pods cannot start, choose another tag. An older digest works too, but then you have pinned the app yourself and it is no longer followed (`DigestPinned`). |
| `Recalled` | You went back over several updates at once, and the registry has not answered since. | Nothing. When it answers, the image that the tag points to then counts as the one that you went back from. |
| `Reverted` | Another tool put the image field back again, less than a day after it had been repaired. | See [kubectl apply, Helm and GitOps](#kubectl-apply-helm-and-gitops). |
| `NamespaceHalted` | An update of another app in this namespace failed. | Repair that app, or wait a day. |
| `NotSettled` | A rollout that Watchtower-K8s did not start is not finished. Reported after 3 runs in a row. | Look at the pods; that rollout has to finish. |
| `NotRunning` | No pod of the app has started yet. Its node may be away, or its image cannot be pulled. | Look at the pods. It goes on when one has started. |
| `Paused` | The Deployment is paused. | `kubectl rollout resume`. |
| `OnDelete` | The update strategy is `OnDelete`, so a rollout would replace nothing. | Use `RollingUpdate`. |
| `Partitioned` | The StatefulSet has a partition above 0. | Set the partition to 0. |
| `ScaledToZero` | The app has no replicas, or the DaemonSet matches no node. | Scale it up. |
| `Terminating` | The app is being deleted. | Nothing. |
| `Owned` | Another controller (an operator) manages this workload and would undo changes. | Update it through the operator. If the owner is itself a Deployment, StatefulSet or DaemonSet, annotate the owner. |
| `DigestPinned` | You wrote the image with a digest, or going back brought one back, so there is no tag to follow. | Remove the digest if you want it followed. |
| `PullPolicy` | `imagePullPolicy` is `Never`: the node never asks for a new image. | Change it, or use monitor-only. |
| `InvalidImage` | The image name cannot be read. | Correct the image name. |
| `ShortName` | The image has no registry host, such as `team/app`, and it is not certain that it comes from Docker Hub: not every pod shows it, or Docker Hub does not know the image that runs. That is so for an image that you loaded on the node yourself. | Write the image with its registry host, for Docker Hub `docker.io/team/app` or `docker.io/library/nginx`. |
| `NoPlatform` | The new image has no variant for the platforms of the cluster. | Wait for the publisher, or check `--platforms`. |
| `InvalidConfig` | An annotation has a value that is not valid. The app is not followed until it is corrected; there is no fallback to a default. | Correct the annotation that the Event names. |
| `StateInvalid` | The state annotation could not be read. It is built again. | Nothing. |
| `StateVersion` | The state annotation was written by a newer version. It is left alone. | Update the controller. |
| `StateLost` | The state annotation was removed after an update. The running image is taken as current, so it is not rolled twice. With `IfNotPresent` this counts as going back, so the next run says `RolledBack`. | Find out what removes the annotation. |
| `PullSecretForbidden` | The controller may not read the pull secret of the pods. | See [Pull secrets](#pull-secrets). |
| `Superseded` | The app was changed while its rollout was open, for example by `kubectl rollout undo`. Reported as `UpdateFailed`. | Nothing, if it was you. |
| `CheckFailed:<class>` | The registry could not be asked. The state is kept and the check comes again in the next run. Reported after 3 runs in a row. The other containers of the app wait for at most a day. They wait as long as it lasts when this container has `imagePullPolicy: Always`, because every new pod needs its image too. | See the next table. The `lookup` line in the log has the cause. When only the controller cannot read this image and your nodes still can, name the other containers in `watchtower-k8s/containers` to update them without this one. Never do that when the image is gone from the registry: the new pods could not start. |

| Class of `CheckFailed` | Meaning | What to do |
| --- | --- | --- |
| `NotFound` | The registry does not know the tag, or no longer has the digest behind it. Some registries also answer this for private images. | Check the name, or configure credentials. |
| `Unauthorized` | The registry wants credentials, or refused them. | See [Registries](#registries). |
| `RateLimited` | The registry answered 429. It is left alone for the time it asks for, 1 minute to 1 hour. | Use an account, or a longer `--interval`. |
| `Unreachable` | No connection, no DNS answer, a certificate that is not trusted, too slow, or an address that is not public. | Check the network, `--ca-file` and `--private-registries`. |
| `Registry` | The registry gave an answer that cannot be used, such as a server error. | Look at the registry. |
| `Budget` | Half of the pulls that this registry allows are used, and the rest is left to your nodes; or this namespace used up its share of the run. | Wait, or use an account. |
| `NodeLocal` | The image host is `localhost` or a loopback address, which means the node and not the controller. | See [Node-local registries](#node-local-registries-such-as-the-microk8s-addon). |

Codes that are your own decision (`DigestPinned`, `Owned`, `PullPolicy`, `ScaledToZero`) and those that need nothing (`NotRunning`, `ImageIDUnknown`, `AlreadyCurrent`) are only in the log with `--log-level=debug`. With the annotation `watchtower-k8s/enable: "true"` the first four are reported like the others.

## Settings

### Annotations

They belong on the Deployment, StatefulSet or DaemonSet itself, not on its pod template, and are read in every run. Settings are never read from the pod template or from the image, so the publisher of an image cannot change how it is rolled.

| Annotation | Values | Meaning |
| --- | --- | --- |
| `watchtower-k8s/enable` | `"true"`, `"false"` | `"false"`: leave this app alone. `"true"`: update it also when it is a StatefulSet or a DNS server, or when the controller runs with `--all=false`. |
| `watchtower-k8s/monitor-only` | `"true"`, `"false"` | Report new images, never update. It is on when the flag or the annotation says so. The cooldown runs meanwhile: when you switch this off, a new image that was found more than a day ago is used in the next run. |
| `watchtower-k8s/containers` | container names, separated by commas | Follow only these containers. Default: all containers and init containers. A container that you leave out and that has `imagePullPolicy: Always` still gets what its tag points to whenever a pod is replaced, without a wait and without a pull before it. When you do not want that, pin it by digest or give it `IfNotPresent`. |
| `watchtower-k8s/cooldown` | `0` to `720h` | Use this cooldown instead of `--cooldown`. |

In YAML, put the values in quotes: `watchtower-k8s/enable: "false"`.

The controller writes three annotations itself: `watchtower-k8s/state` on the workload, and `watchtower-k8s/restartedAt` and `watchtower-k8s/images` on the pod template. Do not edit them.

### Flags and variables

Every setting is a flag and an environment variable; the flag wins. With the release manifest, a variable is the easiest way:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_COOLDOWN=48h WATCHTOWER_INTERVAL=6h
```

| Flag | Variable | Default | Meaning |
| --- | --- | --- | --- |
| `--interval` | `WATCHTOWER_INTERVAL` | `1h` | Time between two runs, `1m` to `8760h`. Up to 10% is added at random. |
| `--run-once` | `WATCHTOWER_RUN_ONCE` | `false` | Do one run, finish its updates and exit. |
| `--all` | `WATCHTOWER_ALL` | `true` | Follow every app that is not annotated `enable: "false"`. With `--all=false` only apps with `enable: "true"` are followed. |
| `--namespaces` | `WATCHTOWER_NAMESPACES` | empty | Look only in these namespaces. Empty means all. |
| `--system-namespaces` | `WATCHTOWER_SYSTEM_NAMESPACES` | `false` | Follow the core apps in `kube-system`, `kube-public` and `kube-node-lease` too, see [Limits and questions](#limits-and-questions). Not used when `--namespaces` is set. |
| `--exclude-namespaces` | `WATCHTOWER_EXCLUDE_NAMESPACES` | `kube-system,kube-public,kube-node-lease` | Leave these namespaces out as well: a value of your own is added to these three. With `--system-namespaces` only your own are left out. Not used when `--namespaces` is set. |
| `--monitor-only` | `WATCHTOWER_MONITOR_ONLY` | `false` | Report new images, never update. |
| `--dry-run` | `WATCHTOWER_DRY_RUN` | `false` | Change nothing in the cluster and send nothing: no annotation, rollout, Event or webhook. The log says what would be updated, and the `summary` line after it counts such an app as `current`. |
| `--cooldown` | `WATCHTOWER_COOLDOWN` | `24h` | How long a new image waits before it is used, `0` to `720h`. |
| `--pull-first` | `WATCHTOWER_PULL_FIRST` | `true` | Pull the new image on the nodes before anything is restarted. With `false`, DNS servers are only reported. |
| `--max-rollouts` | `WATCHTOWER_MAX_ROLLOUTS` | `1` | How many apps may be updated at the same time, 1 to 100. |
| `--rollout-timeout` | `WATCHTOWER_ROLLOUT_TIMEOUT` | `30m` | Report an update as failed after this time, `1m` to `8760h`. The pull before it gets at least 10 minutes, and large apps get more, see [How an update goes](#how-an-update-goes). |
| `--platforms` | `WATCHTOWER_PLATFORMS` | `auto` | `auto` reads the platforms from the nodes. Or a list such as `linux/amd64,linux/arm64`. |
| `--pull-secrets` | `WATCHTOWER_PULL_SECRETS` | `false` | Use the image pull secrets of the pods of followed apps. |
| `--auth-file` | `WATCHTOWER_AUTH_FILE` | empty | A file in the docker config format with registry credentials. |
| `--ca-file` | `WATCHTOWER_CA_FILE` | empty | A PEM file with extra CA certificates for registries and the webhook. |
| `--insecure-registries` | `WATCHTOWER_INSECURE_REGISTRIES` | empty | Image hosts to reach over plain HTTP, never with credentials. |
| `--private-registries` | `WATCHTOWER_PRIVATE_REGISTRIES` | empty | Image hosts that may have a private address. |
| `--registry-endpoints` | `WATCHTOWER_REGISTRY_ENDPOINTS` | empty | `host=url` pairs: reach the image host `host` at `url`. |
| `--realm-allow` | `WATCHTOWER_REALM_ALLOW` | empty | `registryhost=realmhost` pairs: the token service `realmhost` may get the credentials of `registryhost`. |
| `--notify-url-file` | `WATCHTOWER_NOTIFY_URL_FILE` | empty | A file with the URL of the webhook. |
| `--notify-format` | `WATCHTOWER_NOTIFY_FORMAT` | `json` | `json` or `text`. |
| `--listen` | `WATCHTOWER_LISTEN` | `127.0.0.1:8080` | Where the program answers its own probes and shows its metrics: `:port`, or an IP address with a port. The default exists only inside the pod, so no port is open. `:8080` would open it to the cluster, see [Metrics](#metrics). Empty turns it off, and the probes of the manifest then check nothing. Set the variable and not the flag, because the probes read it too. |
| `--probe` | none | | For the probes of the manifest: ask the running controller in the same container, print its answer and exit. `live` asks `/livez`, `ready` asks `/readyz`. The only variable it reads is `WATCHTOWER_LISTEN`. |
| `--log-level` | `WATCHTOWER_LOG_LEVEL` | `info` | `debug`, `info`, `warn` or `error`. |
| `--version` | none | | Print the version and exit. |

- **Writing flags**: `--name=value`. A flag that is true or false may stand alone: `--monitor-only` is `--monitor-only=true`. Lists are separated by commas.
- **Durations** are whole numbers with a unit: `s`, `m`, `h`, `d` (24 hours) or `w` (7 days), also combined, such as `90s`, `1h30m` or `7d`. Only `0` needs no unit.
- **Mistakes stop the program**: an unknown flag or a value that is not valid gives one line in the log and exit code 2. An empty variable counts as given.
- **Unknown variables** that start with `WATCHTOWER_` do not stop it; their names, never their values, are logged once in the line `variables ignored`.

| Exit code | Meaning |
| --- | --- |
| 0 | Stopped by a signal, `--version`, a `--probe` with a good answer, or a `--run-once` run that could read every namespace. |
| 1 | The cluster configuration, the CA file or the port of the listener could not be used, the nodes may not be listed with `--platforms=auto`, a `--probe` got no good answer, or a `--run-once` run could not read the cluster or one of its namespaces. |
| 2 | A mistake in a flag or variable. |

When a run cannot read the cluster, the controller stays up and tries again after 1, 2, 4 and so on minutes, at most the interval.

### Settings that need a file

`--auth-file`, `--ca-file` and `--notify-url-file` name files, so that secrets are never in a flag or variable. Put them in a Secret and mount it. Leave out what you do not use.

```sh
kubectl create secret generic watchtower-k8s-files -n watchtower-k8s \
  --from-file=config.json --from-file=ca.crt --from-file=notify-url
kubectl patch deployment watchtower-k8s -n watchtower-k8s --patch-file files.yaml
```

`files.yaml`:

```yaml
spec:
  template:
    spec:
      volumes:
        - name: files
          secret:
            secretName: watchtower-k8s-files
      containers:
        - name: watchtower-k8s
          env:
            - name: WATCHTOWER_AUTH_FILE
              value: /files/config.json
            - name: WATCHTOWER_CA_FILE
              value: /files/ca.crt
            - name: WATCHTOWER_NOTIFY_URL_FILE
              value: /files/notify-url
          volumeMounts:
            - name: files
              mountPath: /files
              readOnly: true
```

The auth file and the webhook URL are read again in every run. Restart the controller after a change of the CA file.

## Registries

**Public images** need no setup. The controller asks without an account, as your nodes do. This works for Docker Hub, GitHub (ghcr.io), Quay and every other registry that follows the standard protocol.

### Pull secrets

When a private image has a pull secret in the cluster already, the controller can use that one. This is off by default, because it needs the right to read those Secrets. That right is given per namespace and per Secret, never for the whole cluster:

1. Download `rbac-pull-secrets.yaml` from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases). Set the namespace (twice) and the names of the pull secrets under `resourceNames`, and apply it. Repeat this for each namespace.
2. Switch it on: `kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_PULL_SECRETS=true`

The controller reads only the Secrets that the pods of a followed app name, only those of the two docker config types, and uses them only for apps of the same namespace. They are dropped after each run.

### One file with credentials

With `--auth-file` the controller gets its own credentials and needs no right to read Secrets. The file has the docker config format:

```json
{"auths": {"ghcr.io": {"username": "example", "password": "a-token-that-may-only-read"}}}
```

Use an account or token that may only read. For Docker Hub the key is `https://index.docker.io/v1/`. A `config.json` that uses a credential helper has no passwords in it and does not work; neither do identity tokens. These credentials are used for **every** followed app whose image is on that registry, see [Security and privacy](#security-and-privacy).

Pull secrets come first, then the file. Entries are matched to image names in the way the kubelet does it, and without a match the controller asks without an account.

Registries that give out short-lived passwords through a cloud identity (Amazon ECR private registries, for example) work only with a credential that does not expire.

### Token services on another host

Many registries send clients to a token service first. The controller gives credentials to that service only when it is on the same host and port as the registry, for Docker Hub and GitLab.com, or when you allow it. Otherwise it asks without them, and the log says `credentials not sent to realm <host>, see --realm-allow`. Examples:

- your own GitLab: `--realm-allow=registry.example.com=gitlab.example.com`
- private images on lscr.io: `--realm-allow=lscr.io=ghcr.io`

### Private addresses, private CA and plain HTTP

An image name is chosen by whoever may edit the workload. So that nobody can use the controller to reach into your network, it refuses every registry whose address is not public. Name your own registries, exactly as the image names write them, with the port if there is one:

| Your registry | Setting |
| --- | --- |
| has a private address (home network, cluster service) | `--private-registries=registry.example.lan:5000` |
| has a certificate from your own CA | `--ca-file` as well. The public CAs stay trusted. |
| has no TLS | `--insecure-registries=registry.example.lan:5000`. It may have a private address too. Credentials are never sent to it. |

When the token service of such a registry is on another private host, name that host in `--private-registries` too. Certificate checks cannot be switched off. Loopback and link-local addresses and the API server of the cluster are refused also for the hosts in these lists.

### Node-local registries such as the MicroK8s addon

An image such as `localhost:32000/app:latest` is pulled by the node from itself. For the controller, `localhost` is its own pod. Tell it where that registry is inside the cluster. For the registry addon of MicroK8s:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s \
  WATCHTOWER_REGISTRY_ENDPOINTS=localhost:32000=http://registry.container-registry.svc:5000
```

An endpoint may be `http` or `https` and may have any address, except that of the API server. Credentials are never sent to an endpoint. The same setting points the controller to a mirror or a pull-through registry that your nodes use, for example `docker.io=https://mirror.example.com`.

### What is never done with credentials

They are never sent to another registry than the one they are for, never over plain HTTP, never to an endpoint of `--registry-endpoints` and never along with a redirect to another host. They are never written to a log line, an Event, a metric, an annotation or the webhook. A credential that a registry rejects is not tried again at once but after 1, 2, 4 and so on runs, so that your account is not locked.

### Docker Hub rate limits

Docker Hub limits pulls. In December 2026 its documentation says 100 per 6 hours for each address without an account and 200 with a free account. The check of a tag is a HEAD request, which does not count. Reading the content of an image (a GET of its manifest) counts as a pull. The controller does that once per new digest, once for each older digest that it finds in the pods, once per platform for an image that was loaded on a node by hand, and sometimes to verify an update. It stops these requests when half of the pulls are used, so that the other half is left for your nodes. The first run on a cluster with many Docker Hub images can therefore need more than one round.

## What you see

### Events

Events are on the app: `kubectl describe deployment web`, or `kubectl get events`. Kubernetes keeps them for one hour by default, MicroK8s for 5 minutes, so use the state annotation or the log for older news. At most 20 per namespace and run are made, and 20 more for failures; the log has the rest.

| Reason | Type | When |
| --- | --- | --- |
| `UpdateAvailable` | Normal | A new image was found, with the old and new digest and the time it can be used. When the old one was [loaded by hand](#limits-and-questions), its image ID stands in the place of a digest. |
| `Updating` | Normal | The pods are being replaced. |
| `Updated` | Normal | The rollout finished, and the pods stay up with the new image. |
| `UpdateUnverified` | Warning | The rollout finished, but no pod reports the new image. Usually the nodes pull through a mirror or cache that is behind. It is not rolled again for this image. Or the app was scaled to 0 before its new pods could be checked. |
| `UpdateFailed` | Warning | The image could not be pulled, the cluster refused the update, or the rollout failed, took too long or was superseded. |
| `Skipped` | Warning | Something keeps the app from being followed or updated, with the codes from [the table above](#why-was-my-app-not-updated). |

The pull containers also make the Events `Pulling`, `Pulled` and sometimes `Failed` of the kubelet on the pods. They are listed by `kubectl describe pod` under `Ephemeral Containers`, always as failed to start, which is right: they are only there for the pull. They are gone when the pod is replaced.

### Log

One line per report, with `key=value` pairs, on standard output. The digests are shortened here:

```text
time=2026-12-19T10:00:00Z level=info msg=started version=0.2.0 listen=127.0.0.1:8080 interval=1h run_once=false all=true exclude_namespaces=kube-system,kube-public,kube-node-lease monitor_only=false dry_run=false cooldown=24h pull_first=true max_rollouts=1 rollout_timeout=30m platforms=auto pull_secrets=false auth_file=false ca_file=false notify=false log_level=info
time=2026-12-19T10:00:01Z level=info msg=UpdateAvailable kind=Deployment namespace=default name=web container=app image=ghcr.io/example/app:stable old=sha256:1111... new=sha256:2222... text="app: ghcr.io/example/app:stable sha256:1111... to sha256:2222..., eligible at 2026-12-20T10:00:01Z"
time=2026-12-19T10:00:01Z level=warn msg=lookup image=registry.example.com/team/api:stable result=Unauthorized detail="HEAD registry.example.com: status 401"
time=2026-12-19T10:00:01Z level=info msg=summary workloads=12 containers=15 current=13 pending=1 available=0 held=1 pulling=0 rolling=0 failed=0 unverified=0
time=2026-12-20T10:32:12Z level=info msg=Updating kind=Deployment namespace=default name=web text="app=sha256:2222..."
time=2026-12-20T10:34:13Z level=info msg=Updated kind=Deployment namespace=default name=web text=app
time=2026-12-21T04:10:40Z level=warn msg=UpdateFailed kind=Deployment namespace=default name=blog text="the progress deadline was exceeded; to go back: kubectl set image -n default deployment/blog php=docker.io/example/blog:2@sha256:3333..."
```

`listen` in the first line is an address inside the pod, not an open port. `debug` adds a line for every registry check that worked, for every pull that was asked for, and the codes that were reported before.

### Webhook

There is one generic webhook and nothing else: no built-in e-mail or chat services and no templates. The URL is often a secret, so it is read from a file (see [Settings that need a file](#settings-that-need-a-file)). The URL may be `http` or `https` and may have a private address. Use `https` for everything outside the cluster. End the name of a receiver inside the cluster with `.svc`, as in `ntfy.tools.svc`: `ntfy.tools` alone may also be a host on the internet.

A run with news sends one POST; a run without news sends nothing. A failed POST is logged and counted, not repeated. The JSON body, formatted here for reading:

```json
{
  "version": 1,
  "title": "watchtower-k8s",
  "text": "Updated Deployment default/web: app",
  "message": "Updated Deployment default/web: app",
  "content": "Updated Deployment default/web: app",
  "events": [
    {
      "reason": "Updated",
      "type": "Normal",
      "namespace": "default",
      "kind": "Deployment",
      "name": "web",
      "container": "",
      "image": "",
      "old": "",
      "new": "",
      "text": "app",
      "time": "2026-12-20T10:34:13Z"
    }
  ]
}
```

`text`, `message` and `content` are the same text, one line per event, because receivers look for different names. The fields `container`, `image`, `old` and `new` are filled for `UpdateAvailable`. With `--notify-format=text` the body is only that text, which suits ntfy, for example. A message has at most 20 events per namespace and about 16 KiB of text, failures first, and then the line `and N more`.

### Metrics

`/metrics`, in the Prometheus text format. No metric has the name of an app, image or host in it.

**No port is open for it.** The program answers on `127.0.0.1:8080`, which exists only inside its own pod. The manifest names no port and has no Service, and its NetworkPolicy refuses every incoming connection. You need nothing of this section to use Watchtower-K8s. To look at the metrics on your own computer, at `http://127.0.0.1:8080/metrics`, for as long as this command runs:

```sh
kubectl port-forward -n watchtower-k8s deployment/watchtower-k8s 8080
```

| Metric | Type | Meaning |
| --- | --- | --- |
| `watchtower_build_info{version}` | gauge | Always 1, with the version. |
| `watchtower_scans_total` | counter | Runs, the failed ones included. |
| `watchtower_scans_failed_total` | counter | Runs that could not read the cluster or one of its namespaces. |
| `watchtower_last_scan_timestamp_seconds` | gauge | End of the last run. |
| `watchtower_scan_duration_seconds` | gauge | Duration of the last run. |
| `watchtower_containers_scanned` | gauge | Containers checked in the last run. |
| `watchtower_containers_updated` | gauge | Containers updated since the last run began. |
| `watchtower_containers_failed` | gauge | Containers with the status `failed`. |
| `watchtower_containers{status}` | gauge | Containers by status, as in the state annotation. |
| `watchtower_rollouts_total{result}` | counter | Updates: `started`, `completed`, `unverified`, `failed`. |
| `watchtower_registry_lookups_total{result}` | counter | Registry checks: `ok`, `unauthorized`, `not_found`, `rate_limited`, `error`. |
| `watchtower_notify_errors_total` | counter | Webhook messages that could not be sent. |

**Only for Prometheus** you open the port yourself. First let the program answer on the network of the cluster:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_LISTEN=:8080
```

The NetworkPolicy of the manifest still lets no other pod reach it (on clusters whose network plugin enforces NetworkPolicies), so add a rule. For a Prometheus in the namespace `monitoring`:

```yaml
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: watchtower-k8s-metrics
  namespace: watchtower-k8s
spec:
  podSelector:
    matchLabels:
      app.kubernetes.io/name: watchtower-k8s
  policyTypes: [Ingress]
  ingress:
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: monitoring
      ports:
        - protocol: TCP
          port: 8080
```

Then add a Service, and scrape `watchtower-k8s-metrics.watchtower-k8s.svc:8080`, or let a ServiceMonitor select the label and the port `metrics`:

```yaml
apiVersion: v1
kind: Service
metadata:
  name: watchtower-k8s-metrics
  namespace: watchtower-k8s
  labels:
    app.kubernetes.io/name: watchtower-k8s
spec:
  selector:
    app.kubernetes.io/name: watchtower-k8s
  ports:
    - name: metrics
      port: 8080
```

This closes it again:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_LISTEN-
kubectl delete service,networkpolicy watchtower-k8s-metrics -n watchtower-k8s
```

### Health

| Path | Answers 200 when |
| --- | --- |
| `/healthz`, `/livez` | the last run ended, or the current one made progress, within 2 times the interval plus 15 minutes |
| `/readyz` | a run could read the cluster since the start |

The probes of the manifest do not come over the network: Kubernetes starts the program a second time in the container, with `--probe=live` or `--probe=ready`, and that asks the listener. The listener answers GET requests only, over plain HTTP, without a login. It serves nothing secret and logs nothing about who asks.

## Install variants and rights

### Cluster-wide

`install.yaml` is the variant of the quick start: one controller for all namespaces, except the excluded ones.

| Right | Why |
| --- | --- |
| Deployments, StatefulSets, DaemonSets: `get`, `list` | Find the apps, and read one again right before a change. |
| Deployments, StatefulSets, DaemonSets: `patch` | Write the state annotation, and update an app: the annotations of the pod template and the digest behind the tag. |
| Pods: `list` | See which image the pods run, whether they are ready, and the names of their pull secrets. |
| Pods, ephemeral containers: `patch` | Pull the new image on the node before anything is restarted. Without this right, or with `--pull-first=false`, apps are updated without that step and DNS servers are only reported. |
| Events: `create` | Report. |
| Nodes: `list` (own ClusterRole `watchtower-k8s-nodes`) | Know the platforms. Only for `--platforms=auto`: set `--platforms` and you can delete this ClusterRole and its binding. |
| Secrets: `get`, by name (`rbac-pull-secrets.yaml`, not installed by default) | Use pull secrets, only with `--pull-secrets`. |

Never granted: listing or watching Secrets, watching anything, creating, updating or deleting workloads or pods, running commands in pods, and reading ReplicaSets, ServiceAccounts, Namespaces or Leases.

**Know what `patch` means.** Kubernetes cannot limit it to a digest and a few annotations. Whoever may patch workloads can let them run any image, with any Secret and ServiceAccount of their namespace; the same holds for ephemeral containers. Whoever takes over this controller therefore controls every namespace it has the right for, and `--exclude-namespaces` is a setting, not a limit on that right. So give only cluster admins access to the namespace `watchtower-k8s`, and use the next variant when you need the controller in a few namespaces only.

### Namespaced

`install-namespaced.yaml` creates nothing that is cluster-wide. **The trade-off: the right to patch workloads equals admin of that namespace**, but only of the namespaces you choose. The rest of the cluster is out of reach.

If you installed `install.yaml` before, take its cluster-wide rights away first, because the other file does not do that. The namespace exists then, so go on with step 2:

```sh
kubectl delete clusterrolebinding,clusterrole watchtower-k8s watchtower-k8s-nodes
```

1. Create the namespace of the controller, with the strictest Pod Security level:

   ```sh
   kubectl create namespace watchtower-k8s
   kubectl label namespace watchtower-k8s pod-security.kubernetes.io/enforce=restricted
   ```
2. Download the file from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases) and replace the example values: the namespace `apps` in the Role, in the RoleBinding and in `--namespaces`, and `--platforms`, which has to be set here (`kubectl get nodes -L kubernetes.io/os,kubernetes.io/arch` shows yours).
3. For more namespaces, repeat the Role and the RoleBinding for each and list all of them in `--namespaces`.
4. `kubectl apply -f install-namespaced.yaml`

### As a CronJob, for example only at night

With `--run-once` the program does one run, finishes the updates of that run and stops. In a CronJob you choose the time (`timeZone` needs Kubernetes 1.27; leave it out before). Install one of the variants above, delete its Deployment (`kubectl delete deployment watchtower-k8s -n watchtower-k8s`) and apply this. Take the `image` line from the release manifest, where it is pinned by digest. The settings of the deleted Deployment do not come along: add yours to `args`. After the namespaced install these are at least its `--namespaces` and `--platforms`, without them every run ends with exit code 1.

```yaml
apiVersion: batch/v1
kind: CronJob
metadata:
  name: watchtower-k8s
  namespace: watchtower-k8s
spec:
  schedule: "0 3 * * *"
  timeZone: Etc/UTC
  concurrencyPolicy: Forbid
  jobTemplate:
    spec:
      backoffLimit: 0
      template:
        spec:
          serviceAccountName: watchtower-k8s
          automountServiceAccountToken: true
          enableServiceLinks: false
          restartPolicy: Never
          nodeSelector:
            kubernetes.io/os: linux
          securityContext:
            runAsNonRoot: true
            runAsUser: 65532
            runAsGroup: 65532
            seccompProfile:
              type: RuntimeDefault
          containers:
            - name: watchtower-k8s
              image: ghcr.io/paulus1337/watchtower-k8s:0.2.0
              args:
                - --run-once
                - --cooldown=20h
              resources:
                requests:
                  cpu: 10m
                  memory: 16Mi
                limits:
                  cpu: 200m
                  memory: 128Mi
              securityContext:
                allowPrivilegeEscalation: false
                readOnlyRootFilesystem: true
                capabilities:
                  drop: [ALL]
```

The cooldown is 20 hours on purpose. Two nightly runs are never exactly 24 hours apart, so with `24h` a new image would often wait one more night.

- The run ends when every update is finished and nothing waits any more. After 4 times `--rollout-timeout` (2 hours) it starts no other update; the next run goes on.
- `NotSettled` and `CheckFailed` are reported the first time instead of after 3 runs.
- What waits a day after a failure (`Retry`, `NamespaceHalted`) is tried again in the second run after it, because the next run starts a little less than 24 hours later.
- A wrong registry password is sent once in every run instead of less and less often.
- There are no health paths and no metrics.
- To update Watchtower-K8s itself, put the `image` line of the new release in the CronJob. Applying the whole manifest creates the Deployment again, which then updates apps at any hour; delete it again if you do.

### Does your cluster enforce these rights?

RBAC manifests protect nothing when the API server does not enforce RBAC. MicroK8s without its `rbac` addon is such a cluster: there, every pod with a token may do everything. Check it with a ServiceAccount that should have no rights:

```sh
kubectl auth can-i list secrets --as=system:serviceaccount:default:default -A
```

`no` is good. `yes` means that RBAC is off, or that this ServiceAccount was given far too much. On MicroK8s, `microk8s enable rbac` switches it on; check first which of your other apps rely on the open state.

## Security and privacy

**What it talks to**, and nothing else:

- the API server of its own cluster;
- the registries of the images of followed apps, their token services, and the hosts those registries redirect to;
- your webhook, if you set one.

There is no telemetry, no check for new versions and no download at run time. A registry sees what it also sees when your nodes pull: your address and the image name, and your account if you gave one. It also sees the name and version of this program, in the `User-Agent` header. The names of public registries, and of a webhook with `https` unless its name ends with `.svc`, are looked up as they are. Only when that gives no answer are the `hostAliases` of the pod and the search domains of your network used, which pods otherwise try first. The webhook gets the names of apps, namespaces and images, so choose a receiver you trust. An image name has the host name or IP address of its registry in it, also of a private one. Names and addresses of nodes are not sent, and pod names only when an image could not be pulled for them.

**What can reach it**: nothing, by default. The manifest has no Service and names no port. The listener for the probes and the metrics is bound to the loopback address of its own pod, and a NetworkPolicy refuses every incoming connection. The controller only makes connections itself.

**What it stores.** The state annotation on each followed app holds image names, digests, times and codes. The pod template gets the time of the restart and the digests. The program writes no file and has no volume and no database. Credentials and tokens are only in memory.

**What someone with rights in one namespace can do with it:**

- They can opt their own apps in and out, and set their cooldown. They cannot make the controller update an app in another namespace, and they cannot hold up the updates there.
- They choose the image names, so they can make the controller ask a public registry about a tag. They cannot make it reach a private address, the API server or a node, unless you opened that registry yourself. One namespace can use at most 10 minutes of registry time in a run.
- With `--pull-secrets`, only Secrets of their own namespace that you named are used, and only for their apps.
- With `--auth-file`, the credentials are used for every followed app that names that registry. The owner of an app can so learn the digest of a private tag that these credentials can read. They never see the credential, and they do not get the image. Use pull secrets if this matters to you.

**The image** holds one static file and nothing else: no shell, no package manager, no operating system. It is about 2 MB. The program itself is written entirely in Rust, without `unsafe` code. Three parts below it are not all Rust: the encryption library `ring` is partly C and assembly, and every static Rust program on Linux has the C library musl and the small unwinder of LLVM in it. It runs as user 65532 with a read-only root file system, without capabilities, and in a namespace with the `restricted` Pod Security level.

**Verify a release before you install it.** Each image is signed by the release workflow of this repository, without a long-lived key. You need cosign 3 and the GitHub CLI:

```sh
VERSION=0.2.0
curl -fsSLO "https://github.com/Paulus1337/Watchtower-K8s/releases/download/v$VERSION/install.yaml"
IMAGE="$(sed -n 's/^ *image: //p' install.yaml)"

cosign verify "$IMAGE" --annotations="version=$VERSION" \
  --certificate-identity="https://github.com/Paulus1337/Watchtower-K8s/.github/workflows/release.yml@refs/heads/main" \
  --certificate-oidc-issuer=https://token.actions.githubusercontent.com

gh attestation verify "oci://$IMAGE" --repo Paulus1337/Watchtower-K8s \
  --signer-workflow Paulus1337/Watchtower-K8s/.github/workflows/release.yml --source-ref refs/heads/main
```

The first command checks the signature and the version in it, the second the build provenance. With `--predicate-type https://cyclonedx.org/bom` the second one checks the list of components (SBOM). The tag `X.Y.Z` is one release, `X.Y` moves with its patch releases, and `latest` is the newest release. The manifests of a release name its version and digest. The same images, with the same digests, are on Docker Hub as `docker.io/paulus1337/watchtower-k8s`; their signatures are only on ghcr.io.

**Limits you should know:**

- Signatures of the images you follow are not checked. The cooldown gives time, but whoever can push to the tag decides what you run. If you need signed images, check them at admission, for example with Kyverno or the Sigstore policy controller.
- The listener has no login. By default only its own pod can reach it. When you open it with `WATCHTOWER_LISTEN`, the NetworkPolicy of the manifest keeps others away, and that needs a network plugin that enforces it. Without one, a pod in your cluster can read the metrics and keep the port busy.
- On networks with NAT64, only the well-known prefix `64:ff9b::/96` is recognised. With a prefix of your own, private IPv4 addresses behind it look public to the controller. Limit its outgoing traffic with a network policy there.
- Very large objects are not followed, and this is not reported: a workload with more than 64 containers, with more than 64 KiB of names, images and own annotations, or with a state annotation above 256 KiB.

## kubectl apply, Helm and GitOps

**With `imagePullPolicy: Always` there is nothing to know**, except after [going back](#going-back-to-the-old-version). The controller only adds annotations. Your image field stays as it is, and no tool fights with it.

**With `IfNotPresent`** the digest is written behind the tag in the cluster, and your own manifest does not have it:

| What you do | What happens |
| --- | --- |
| `kubectl diff` | It shows the digest as a difference. |
| `kubectl apply`, `helm upgrade` (Helm 3) | The image field gets the plain tag back, also when you changed something else. The pods restart with the older image that the node has under this tag, and a node that has none pulls the newest one. When they run another image than before, the controller writes the digest again in its next run, so the app restarts twice. Until then the state annotation has the reason `Repair`. As long as the app is up, this waits when a new image of another container with `Always` has to wait. |
| `kubectl apply --server-side`, Helm 4 | They stop with a conflict on the image field, because the controller owns it now. |
| Argo CD or Flux with automatic sync | They put the plain tag back every time. |
| You change the tag in the cluster, with `kubectl edit` or a dashboard | Remove the `@sha256:...` behind it as well. Kubernetes ignores the tag when there is a digest, so the old version keeps running until the next update. `kubectl set image` with the new tag alone does it right. |
| Any of these after an update that **failed** | This counts as [going back](#going-back-to-the-old-version). The controller does not use the failed image again, but a node that has no older image under the tag pulls it. |

The controller writes the digest again once. When that holds for a day, it is forgotten. When a tool puts the field back again before that, the controller stops, reports `Reverted` and leaves the app alone for a week. After that it only goes on when there is a newer image. So it never fights with another tool.

**The remedy is one line** in the manifest, chart value or Git repository of that app: `imagePullPolicy: Always`. The price is that the node has to reach the registry whenever a pod of the app starts.

**Annotations belong in Git as well**: Flux removes annotations that were added with `kubectl annotate`. On a chart, set them on the Deployment and not on its pods. The annotations of the controller itself are left alone by both tools in their normal mode. A sync that replaces whole objects (`Replace=true` in Argo CD) removes them, which restarts the pods. After an update an app with `IfNotPresent` can then stay on the older image of its node until the next new one (`StateLost`, then `RolledBack`).

When Git is your source of truth for versions, a tool that updates Git fits better than this one.

## Coming from watchtower

Compared with the maintained watchtower, [nicholas-fedor/watchtower v1.25.1](https://github.com/nicholas-fedor/watchtower/tree/v1.25.1) (16 December 2026). The prefixes `WATCHTOWER_` and `watchtower_` are the same, but the names behind them are our own and match only partly. Only `WATCHTOWER_RUN_ONCE`, `WATCHTOWER_MONITOR_ONLY` and `WATCHTOWER_LOG_LEVEL` mean the same, so do not paste your old settings.

| watchtower | Watchtower-K8s |
| --- | --- |
| Follows every container unless a label says no; `--label-enable` to opt in | The same with an annotation; `--all=false` to opt in. StatefulSets and some DNS servers are only reported until you say yes. |
| Labels `com.centurylinklabs.watchtower.*` on the container, also from the image | Annotations `watchtower-k8s/*` on the workload, never from the image |
| Container names as arguments, `--disable-containers`, filters by image name or label | Left out. Use the annotation, `--namespaces` and `--exclude-namespaces`. An argument that is not a flag is an error. |
| `--scope` for several instances | Not needed: `--namespaces` and the namespaced install |
| `--include-stopped`, `--revive-stopped`, `--include-restarting` | Not needed: a stopped app has 0 replicas and is never started. An app that is down or keeps restarting is updated like the others. |
| `--interval`, `WATCHTOWER_POLL_INTERVAL`: seconds, default 86400 | `--interval`, `WATCHTOWER_INTERVAL`: a duration such as `1h`, which is the default |
| `--schedule` with a cron expression, `TZ` | `--run-once` in a CronJob, which has a `timeZone` field |
| `--run-once`, always exit code 0 | `--run-once`, exit code 1 when the cluster could not be read |
| `--update-on-start` | Not needed: the first run starts at once |
| `--monitor-only` still pulls the image | `--monitor-only` only asks the registry |
| `--label-take-precedence` | Left out: monitor-only is on when either side says so |
| `--no-pull` | Left out: the registry decides what is new |
| Images with a digest are skipped silently | Held as `DigestPinned`, except for a digest that the controller wrote itself |
| `--cooldown-delay`: off by default, counts from the build time written in the image | `--cooldown`: 24 hours by default, counts from when the controller first saw the content |
| Settings for the platform used by the cooldown | `--platforms`; every comparison is per platform |
| `--rolling-restart` | Not needed: the update strategy, readiness probes and `minReadySeconds` of the app do this |
| Puts the old container back when the new one cannot start | Kubernetes keeps old pods until new ones are ready, as far as the update strategy allows. Reported as `UpdateFailed`, with the command that goes back. |
| `--stop-timeout`, stop signal label | Not needed: `terminationGracePeriodSeconds` and `preStop` in the pod |
| `--no-restart` | `--monitor-only`, or `--dry-run` for the log only |
| `--cleanup`, `--remove-volumes`, disk space checks | Not needed: the kubelet deletes unused images and guards the disk, see [Limits and questions](#limits-and-questions) |
| Dependencies between containers | Containers of one pod roll together; there is no order between apps, but only one is updated at a time |
| Lifecycle hooks | Left out: they would need the right to run commands in your pods. Use init containers and the hooks of the pod. |
| `copy-file` label | Not needed: use a ConfigMap, Secret or volume |
| Compose jobs are not touched | Jobs and CronJobs are not followed; with the pull policy `Always` each run pulls the tag anyway |
| Updates itself | Never: apply the manifest of the next release |
| Builds images from Git | Left out: use a CI system |
| Changelog links | Left out: `UpdateAvailable` has the old and new digest |
| `REPO_USER` and `REPO_PASS` for every registry | Left out on purpose: credentials belong to one registry |
| `config.json`, credential helpers | `--auth-file` or `--pull-secrets`; no helpers |
| `--registry-tls-skip` | Left out: `--ca-file`, or `--insecure-registries` for named hosts, without credentials |
| `--registry-tls-min-version` | Always TLS 1.2 or newer |
| Mirrors from the Docker daemon | `--registry-endpoints`; the settings of the nodes cannot be seen from inside the cluster |
| Any registry address is allowed | Private addresses only for `--private-registries`, `--insecure-registries` and `--registry-endpoints` |
| Credentials go to every token service a registry names | Only to the known ones and those in `--realm-allow` |
| `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` | Not read, see [Limits](#limits-and-questions) |
| `--warn-on-head-failure` | Not needed: `CheckFailed` after 3 failed runs in a row |
| Notification URLs for many services, templates, levels, host name in the title | One webhook with a fixed format (`--notify-url-file`, `--notify-format`); nothing is sent when there is no news or at a start |
| HTTP API to trigger updates and read the inventory, with a token | Left out: a remote trigger is a risk in a cluster. To run now, restart the controller. |
| `/v1/metrics` with a token | `/metrics` without a token, only inside its own pod until you open it |
| `watchtower_containers_scanned`, `_updated`, `_failed`, `watchtower_scans_total` | The same names, plus our own. The metrics about Docker do not exist. |
| `/livez`, `/readyz`, `/startupz`, `--health-check` | `/livez` (also `/healthz`), `/readyz` and `--probe` |
| `--log-level` from `panic` to `trace`, several log formats | `debug`, `info`, `warn`, `error`; one format on standard output |
| Options for the Docker connection | Not needed: the ServiceAccount and RBAC |
| Exit codes 0 and 1 | 0, 1 and 2 (a mistake in the settings) |

## Limits and questions

**Is my app away during an update?** That depends on its strategy, not on this controller. A Deployment with the default strategy starts the new pod before it stops the old one. With `Recreate`, or a DaemonSet, the app is away for as long as it needs to start; the image is by then on the nodes that ran it, up to 8 of them.

**What if the registry is down at that moment?** An app with `IfNotPresent` starts from the image that was pulled before. With `Always` the node asks the registry again at every start of a container, whoever starts it, and waits until it answers. So use `IfNotPresent` for an app that your nodes need to reach the internet, such as your own DNS server.

**`IfNotPresent` or `Always`?** Both are followed, with any tag. With `IfNotPresent` only the controller decides when a new image comes: from the first update on, every pod on every node uses exactly the image whose digest is behind the tag, also after a restart and while the registry is down. That lasts as long as the digest is there: `kubectl apply` or `helm upgrade` with the plain tag takes it out, see [kubectl apply, Helm and GitOps](#kubectl-apply-helm-and-gitops). With `Always` your image field never changes, which suits GitOps, but every pod that starts takes what the tag points to at that moment, also an image that is still in its cooldown. To switch an app, change the policy in your manifest or in the cluster, here for the container `web`:

```sh
kubectl patch deployment web -n default -p '{"spec":{"template":{"spec":{"containers":[{"name":"web","imagePullPolicy":"IfNotPresent"}]}}}}'
```

When you switch to `Always` in the cluster, take the `@sha256:...` out of the image field as well, or the controller goes on writing the digest there. Applying your manifest with the plain tag and `Always` does both.

**Several nodes and `IfNotPresent`.** Until its first update an app has only the tag in its image field. A pod that starts on another node can then get an older image that this node still has under the tag. The controller sees that in its next run and writes the digest of the newest image behind the tag, which restarts the app once. It does so when the registry still knows the older image, and only with a newest image that it has known for as long as the cooldown. Otherwise the app waits for the next new image. The older image stays on the node under its own digest until the kubelet deletes it.

**Can it update the core apps of the cluster?** Yes, when you set `WATCHTOWER_SYSTEM_NAMESPACES=true`. With `--namespaces`, as in the namespaced install, that setting is not used: name `kube-system` there instead, with the Role for it. Then the Deployments and DaemonSets in `kube-system`, `kube-public` and `kube-node-lease`, such as the network plugin or a storage driver, are followed like every other app, with any tag. It is off by default, because most distributions update these apps themselves, and because a new network plugin interrupts the network of a node for a moment. Set `watchtower-k8s/monitor-only: "true"` on the ones that you want to update yourself. The API server, etcd and the scheduler do not run as a Deployment or DaemonSet in most clusters, and are then not touched. A part of the control plane that does, such as a cloud controller manager, is followed as well.

**My tag never moves.** Then nothing ever happens. Many projects never change a tag such as `1.27.3`; use `1.27`, `1` or `stable` if the publisher offers them.

**How do I freeze an app?** With `watchtower-k8s/enable: "false"`. An image that you pin by digest yourself stays as well, unless it is the `previous` one of the state annotation: writing that one is [going back](#going-back-to-the-old-version), until the next new image. But the digest that the controller wrote is no such pin: an app that has it in its image field, also after you copied it to your manifest, is followed as before.

**Do I need a readiness probe?** You should have one. Without it Kubernetes takes a container for ready as soon as it has started, so a broken image can replace all pods before anybody notices. The controller then still reports `UpdateFailed` when the pods do not stay up for a minute, but a `readinessProbe` makes Kubernetes stop at the first bad pod and keep the old ones.

**An app that is short of pods.** The update is finished when as many pods as before are ready, and at least one. But Kubernetes itself may refuse to go on: a Deployment with `maxUnavailable: 0`, or a DaemonSet with `maxUnavailable: 1` and a node that is away, waits for the missing pod first. Such an update ends as `UpdateFailed`. A higher `maxUnavailable` helps.

**Very large apps.** An app that needs longer than twice `--rollout-timeout` (at least 20 minutes) for its rollout no longer counts for `--max-rollouts`, so that the others do not wait for it. Its update is reported as failed after 2 minutes per pod, at most 6 hours, or after `--rollout-timeout` when that is longer.

**What about short names such as `nginx`?** They mean Docker Hub in most clusters, and are then followed. Some nodes (CRI-O with search registries) look in other registries first. The controller asks Docker Hub about a short name only when all pods show that their image came from there. Otherwise it reports `ShortName`, so that the name of an internal image is not sent to Docker Hub. On some nodes (k3s with its folder `agent/images`, Docker 29) an image that you loaded yourself looks as if it came from Docker Hub, so there its name is sent. It is not replaced, because Docker Hub does not know the image that runs: that is a `ShortName` as well. When it is a Docker Hub image, write `docker.io/library/nginx` instead.

**What about images that I load on a node myself**, for example with `ctr image import`? The controller compares them with the image that the registry has under the same tag. The same image is current. Another one counts as older: at the first look it is reported and replaced after the cooldown, also when you built it yourself. One that you load after the first look stays until the tag moves, unless the registry knows it as an older image. Some nodes (k3s with its folder `agent/images`, Docker 29, CRI-O) give a loaded image a digest that no registry knows: at the first look it is replaced once by the one from the registry, also when it is the same. And an image that a node shows under another name, for example after `kind load`, cannot be compared: it counts as current until the tag moves. For an image of your own that has to stay, use `imagePullPolicy: Never` or `watchtower-k8s/enable: "false"`.

**Can I run several controllers?** Yes, when each has its own namespaces. Do not let two of them, or another update tool, follow the same app. Keep each Deployment at 1 replica.

**My cluster reaches the internet only through a proxy.** Proxies are not supported, and proxy variables are not read. If you have a pull-through registry that answers without a login, point `--registry-endpoints` to it.

**My nodes use a mirror.** The controller cannot see that. If the mirror is behind, a rollout can deliver the old image and end as `UpdateUnverified`. Point `--registry-endpoints` to the same mirror.

**Do old images fill up my nodes?** No. The kubelet of each node deletes images that no container uses, the longest unused first, when the disk is 85% full, until it is at 80%. The controller leaves this to the kubelet: it would need root on every node for it, and Kubernetes [advises against other tools](https://kubernetes.io/docs/concepts/architecture/garbage-collection/#containers-images). To keep less, let the kubelet also delete every image that was not used for a week. That is a setting of the node, in the [configuration of the kubelet](https://kubernetes.io/docs/tasks/administer-cluster/kubelet-config-file/), from Kubernetes 1.30 on:

```yaml
apiVersion: kubelet.config.k8s.io/v1beta1
kind: KubeletConfiguration
imageMaximumGCAge: 168h
```

The version before an update then stays on the node for about a week. [Going back](#going-back-to-the-old-version) with the command of the message works after that as well, as long as the registry still has the old image.

**Windows nodes.** Apps there are updated without the pull before, because Windows pods refuse the security settings of the pull container.

**What is not followed?** Jobs, CronJobs, single pods, ReplicaSets, custom resources such as Argo Rollouts, ephemeral containers and image volumes.

## Uninstall

```sh
kubectl delete -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

This deletes the namespace `watchtower-k8s` with everything in it. Your apps keep running, on the image they run now. The Roles of `rbac-pull-secrets.yaml` and of the namespaced install are in other namespaces; delete them with their own files.

In apps with `IfNotPresent` the digest stays behind the tag, so they stay on that image. Do not just apply the plain tag again: the node may still have an older image under it and would start that one. Apply it together with `imagePullPolicy: Always`, or leave the digest until you change the tag, and remove it then: Kubernetes ignores the tag when there is a digest.

To remove the annotations from all workloads in all namespaces, which restarts nothing:

```sh
kubectl annotate deployments,statefulsets,daemonsets --all -A \
  watchtower-k8s/state- watchtower-k8s/enable- watchtower-k8s/monitor-only- watchtower-k8s/containers- watchtower-k8s/cooldown-
```

The two annotations on the pod templates do no harm. Removing them would restart the pods, so leave them.

## Security reports and license

Report a vulnerability in private, as [SECURITY.md](SECURITY.md) describes, never in a public issue. For everything else there is the [issue tracker](https://github.com/Paulus1337/Watchtower-K8s/issues); leave credentials and private names out of it.

Watchtower-K8s is released under the [MIT license](LICENSE).
