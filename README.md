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

Publishers can move tags such as `latest`, `stable` or `16` while your pods keep running the old image. Watchtower-K8s checks registries hourly and asks Kubernetes to roll out updates.

One small container, written in Rust, with no database and no open port. Made for small and home clusters.

[![Watchtower-K8s 0.4.0-dev.2 checks tags, pins digests and watches Kubernetes rollouts.](https://raw.githubusercontent.com/Paulus1337/Watchtower-K8s/main/diagram.svg)](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works)

## Install

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

The stable install follows Deployments and DaemonSets after a 24-hour cooldown. It requires Kubernetes 1.25 or newer and Linux on amd64 or arm64. The [0.4 prerelease](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#try-a-prerelease) requires Kubernetes 1.32 or newer. [Upgrade permissions](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself) before switching images. Watchtower uses `get` on `replicasets.apps` to verify Deployment ownership. Without it, Deployments default to monitoring.

The controller gets the right to change workloads in every namespace. Read first [which rights it needs, and how to give it less](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access), or give it [only the namespaces you choose](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces).

See what it found, or leave Deployment `web` alone:

```sh
kubectl logs -n watchtower-k8s deployment/watchtower-k8s
kubectl annotate deployment web -n default watchtower-k8s/enable=false
```

> [!IMPORTANT]
> A database that runs as a Deployment can update too. Back it up or opt it out before installing. Going back
> to the old image does not bring old data back.

## In development for 0.4

- **Follows regular and init containers** with `Always` or `IfNotPresent`. Updates pin the selected images as `tag@digest`.
- **Uses one controller container** without helper pods, pull DaemonSets or ephemeral containers.
- **Waits a day by default** and starts one rollout at a time.
- **Updates [groups](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) in your order** and can roll them back
  together if the new release fails.
- **Reports changes** through Kubernetes Events, logs, an optional webhook and optional OTLP logs, metrics and traces.
- **Rolls back eligible Deployments and DaemonSets** automatically by default.
- **Updates future [CronJob runs](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs)** with
  `WATCHTOWER_CRONJOBS=true` and separate permissions. Existing Jobs keep their original images.
- **Reports StatefulSet updates by default**. Updating a StatefulSet and recovering a failed update need separate
  opt-ins. The controller skips `kube-system` by default.

## Documentation

The [wiki](https://github.com/Paulus1337/Watchtower-K8s/wiki):

[Install, update, uninstall](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install) | [Dashboard example](https://github.com/Paulus1337/Watchtower-K8s/wiki/Dashboard) | [Environment variables](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables) | [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) | [How it works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works) | [Why was my app not updated](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated) | [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings) | [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries) | [Notifications and metrics](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics) | [kubectl apply, Helm, GitOps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps) | [Security and privacy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy) | [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits) | [Coming from watchtower](https://github.com/Paulus1337/Watchtower-K8s/wiki/Coming-from-watchtower)

Report a vulnerability in private, as [SECURITY.md](SECURITY.md) describes.

---

Unofficial hobby project under the [MIT license](LICENSE). It is not affiliated with [containrrr/watchtower](https://github.com/containrrr/watchtower), [nicholas-fedor/watchtower](https://github.com/nicholas-fedor/watchtower) or Kubernetes, which is a registered trademark of The Linux Foundation. Thanks to both watchtower projects for the idea, and to the Kubernetes community. Please use the [issue tracker](https://github.com/Paulus1337/Watchtower-K8s/issues) here and not theirs.
