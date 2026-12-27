Watchtower-K8s updates the apps of a small or home cluster when the image behind their tag is new. Start with [Install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install).

## Pages

| Page | What you find there |
| --- | --- |
| [Install, update, uninstall](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install) | The first day, the image from Docker Hub, a variant for a few namespaces, a CronJob, how the controller itself is updated |
| [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) | Every right it needs and why, what it never gets, how to give it less |
| [How it works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works) | Which apps are updated, how an update goes, going back to the old version |
| [Apps that belong together](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) | Update several apps as one release, in your order, and all of them back when it fails |
| [Why was my app not updated](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated) | Every status and code, and what to do about it |
| [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings) | Annotations for one app, flags and variables for all apps |
| [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries) | Private images, your own registry, MicroK8s, the limits of Docker Hub |
| [Notifications and metrics](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics) | Events, log, webhook, Prometheus, health |
| [kubectl apply, Helm, GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps) | What they do with an updated app |
| [Security and privacy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy) | What it talks to, what others can do with it, how to verify a release |
| [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits) | `IfNotPresent` or `Always`, core apps of the cluster, old images, mirrors, proxies |
| [Coming from watchtower](https://github.com/Paulus1337/Watchtower-K8s/wiki/Coming-from-watchtower) | The options of watchtower and what takes their place |

## What it never does

- It never picks another tag: `1.27` stays `1.27`, also when `1.28` exists.
- It never writes a digest into an image field: your tag stays as you wrote it, with `imagePullPolicy: IfNotPresent` and with `Always`. The one exception is the way back of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) that you made.
- It never updates a StatefulSet, often a database, unless you ask for it. New images are only reported.
- It never touches the core apps in `kube-system`, `kube-public` and `kube-node-lease`, unless you ask for it with `--system-namespaces` or name them in `--namespaces`.
- It never updates itself, unless you ask for it: the manifest of a release names one version by its digest. With a moving tag such as `latest` in its own Deployment it [follows its own image](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself) like any other app.
- It never goes back by itself, except with a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) that you made, and never fights you when you go back.
- It never opens a port that another pod can reach, unless you ask for it.
- It never keeps a database, writes a file, reads your Secrets (unless you allow it by name) or sends anything about you anywhere.

## About this project

An unofficial open-source hobby project. It is not affiliated with, endorsed by or derived from the archived [containrrr/watchtower](https://github.com/containrrr/watchtower) or the maintained [nicholas-fedor/watchtower](https://github.com/nicholas-fedor/watchtower), a fork that continues it, and uses no code, text or artwork of either. The logo is a new drawing that refers to the lighthouse of watchtower and the wheel of Kubernetes. It is no official logo of either, and Kubernetes is a registered trademark of The Linux Foundation. It is also not related to other projects with a similar name, such as kube-watchtower.

Watchtower itself is for Docker, and for production it advises Kubernetes with GitOps, which this project is not. Please do not contact those projects about Watchtower-K8s: use the [issue tracker](https://github.com/Paulus1337/Watchtower-K8s/issues).
