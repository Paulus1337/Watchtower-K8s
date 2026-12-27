<p align="center">
  <img src="https://raw.githubusercontent.com/Paulus1337/Watchtower-K8s/main/logo.svg" alt="Watchtower-K8s logo" width="160">
</p>

<h1 align="center">Watchtower-K8s</h1>

<p align="center">
  <strong>Keeps the apps in your Kubernetes cluster up to date</strong>
</p>

<p align="center">
  <a href="https://github.com/Paulus1337/Watchtower-K8s/releases"><img src="https://img.shields.io/github/v/release/Paulus1337/Watchtower-K8s?style=flat-square" alt="Release"></a>
  <a href="https://github.com/Paulus1337/Watchtower-K8s/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Paulus1337/Watchtower-K8s/ci.yml?branch=main&style=flat-square&label=CI" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Paulus1337/Watchtower-K8s?style=flat-square" alt="License: MIT"></a>
</p>

Tags such as `latest`, `stable` or `16` move when the publisher pushes a new image, but your pods keep running the old one. Watchtower-K8s asks the registries every hour, has your nodes pull what is new, replaces the pods with a normal Kubernetes rollout and checks that the app comes up again.

One small container, written in Rust, with no database and no open port. Made for small and home clusters.

## Install

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

That is all. Your Deployments and DaemonSets are followed now, and a new image is used 24 hours after it was first seen. You need Kubernetes 1.25 or newer (tested up to 1.38) and a Linux node with an amd64 or arm64 CPU.

The controller gets the right to change workloads in every namespace. Read first [which rights it needs, and how to give it less](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access), or give it [only the namespaces you choose](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces).

See what it found, or leave an app alone, here the Deployment `web`:

```sh
kubectl logs -n watchtower-k8s deployment/watchtower-k8s
kubectl annotate deployment web -n default watchtower-k8s/enable=false
```

> [!IMPORTANT]
> A database that runs as a Deployment is updated too. Within the first day, opt it out with `enable=false` as above, or make a backup: going back to the old image does not bring old data back.

## What it does

- **Follows any tag**, with `imagePullPolicy: IfNotPresent` (on nodes with containerd) and with `Always`. The image field keeps your tag, also in the cluster: no digest is written, except on the way back of a group.
- **Takes care**: it waits a day, pulls before it restarts anything, and updates one app at a time.
- **Updates apps that belong together as one release**, such as the parts of a network plugin: in your order, and all of them back when the new release fails ([groups](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups)).
- **Tells you** in Kubernetes Events, its log, metrics or a webhook. When an update fails, the message has the command that goes back.
- **Only reports** new images of StatefulSets, and leaves the core apps in `kube-system` alone, unless you ask for more.

## Documentation

Everything else is in the [wiki](https://github.com/Paulus1337/Watchtower-K8s/wiki):

[Install, update, uninstall](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install) | [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) | [How it works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works) | [Why was my app not updated](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated) | [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings) | [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries) | [Notifications and metrics](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics) | [kubectl apply, Helm, GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps) | [Security and privacy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy) | [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits) | [Coming from watchtower](https://github.com/Paulus1337/Watchtower-K8s/wiki/Coming-from-watchtower)

Report a vulnerability in private, as [SECURITY.md](SECURITY.md) describes.

---

Unofficial hobby project under the [MIT license](LICENSE). It is not affiliated with [containrrr/watchtower](https://github.com/containrrr/watchtower), [nicholas-fedor/watchtower](https://github.com/nicholas-fedor/watchtower) or Kubernetes, which is a registered trademark of The Linux Foundation. Please use the [issue tracker](https://github.com/Paulus1337/Watchtower-K8s/issues) here and not theirs.
