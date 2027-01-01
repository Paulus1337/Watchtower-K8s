Watchtower-K8s is an independent Kubernetes add-on for container image updates. It follows image tags and asks Kubernetes to roll out approved digests. Start with [Install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install).

These pages describe the 0.4 development tree. Earlier [prereleases](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#try-a-prerelease) may have different permissions and update behavior.
The standard install command follows the latest stable release.

## Pages

| Page | What you find there |
| --- | --- |
| [Install, update, uninstall](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install) | The first day, the image from Docker Hub, prereleases, a variant for a few namespaces, a CronJob, how the controller itself is updated |
| [Environment variables](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables) | Every setting of the controller: how to set one, the ones most people want, all defaults |
| [Dashboard example](https://github.com/Paulus1337/Watchtower-K8s/wiki/Dashboard) | See image updates beside Kubernetes workload readiness in two screenshots |
| [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) | Every right it needs and why, what it never gets, how to give it less |
| [How it works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works) | Which apps are updated, how an update goes, going back to the old version |
| [Apps that belong together](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) | Update several apps in order and roll them back together |
| [Why was my app not updated](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated) | Every status and code, and what to do about it |
| [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings) | Annotations, registry notifications, Update now, flags and files |
| [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries) | Private images, your own registry, registries on the node, the limits of Docker Hub |
| [Notifications and metrics](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics) | Events, log, webhook, OTLP, health |
| [kubectl apply, Helm, GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps) | What they do with an updated app |
| [Security and privacy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy) | What it talks to, what others can do with it, how to verify a release |
| [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits) | `IfNotPresent` or `Always`, core apps of the cluster, old images, mirrors, proxies, versions of Kubernetes |
| [Coming from watchtower](https://github.com/Paulus1337/Watchtower-K8s/wiki/Coming-from-watchtower) | The options of watchtower and what takes their place |

## What it never does

- It never picks another tag: `1.27` stays `1.27`, also when `1.28` exists.
- Updates keep the tag and pin the selected image by digest. Kubernetes handles image pulls when it starts the pod. No helper pods, pull DaemonSets or ephemeral containers are needed.
- StatefulSets start in monitor-only mode. Use `watchtower-k8s/enable: "true"` for one app or `--statefulsets` for all.
  [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) still requires this opt-in.
- It never touches the core apps in `kube-system`, `kube-public` and `kube-node-lease`, unless you ask for it with `--system-namespaces` or name them in `--namespaces`.
- It never updates itself, unless you ask for it: the manifest of a release names one version by its digest. With a moving tag such as `latest` in its own Deployment it [follows its own image](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself) like any other app.
- After a failed update the controller can put back the previous image when it knows the digest and the checks pass.
  [StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery)
  needs a separate opt-in.
- It opens no network port. Kubernetes runs health checks inside the container.
- It keeps no database and writes no files. Access to pull Secrets needs explicit permission. Webhooks and
  [telemetry](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics) are off by default.

## About this project

An unofficial open-source hobby project. It is not affiliated with, endorsed by or derived from the archived [containrrr/watchtower](https://github.com/containrrr/watchtower) or the maintained [nicholas-fedor/watchtower](https://github.com/nicholas-fedor/watchtower), a fork that continues it, and uses no code, text or artwork of either. The logo is a new drawing that refers to the lighthouse of watchtower and the wheel of Kubernetes. It is no official logo of either, and Kubernetes is a registered trademark of The Linux Foundation. It is also not related to other projects with a similar name, such as kube-watchtower.

Thanks all the same: to watchtower for the idea, to the people of containrrr who built the original, to Nicholas Fedor, who maintains the fork that continues it, and to the Kubernetes community, on whose work this project rests.

Watchtower itself is for Docker, and for production it advises Kubernetes with GitOps, which this project is not. Please do not contact those projects about Watchtower-K8s: use the [issue tracker](https://github.com/Paulus1337/Watchtower-K8s/issues).
