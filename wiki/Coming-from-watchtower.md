Compared with the maintained watchtower, [nicholas-fedor/watchtower v1.26.0](https://github.com/nicholas-fedor/watchtower/tree/v1.26.0) (23 December 2026). The prefixes `WATCHTOWER_` and `watchtower_` are the same, but the names behind them are our own and match only partly. Only `WATCHTOWER_RUN_ONCE`, `WATCHTOWER_MONITOR_ONLY` and `WATCHTOWER_LOG_LEVEL` mean the same, so do not paste your old settings. A variable of the old watchtower that we do not have is named once in the log line `variables ignored` and changes nothing. `WATCHTOWER_LOG_LEVEL` takes only `debug`, `info`, `warn` and `error`: with another value, such as `trace`, the controller does not start and says why.

| watchtower | Watchtower-K8s |
| --- | --- |
| Follows every container unless a label says no; `--label-enable` to opt in | The same with an annotation; `--all=false` to opt in. StatefulSets and some DNS servers are only reported until you say yes: for one app with the annotation, for all StatefulSets with `--statefulsets`. |
| Labels `com.centurylinklabs.watchtower.*` on the container, also from the image | Annotations `watchtower-k8s/*` on the workload, never from the image |
| Container names as arguments, `--disable-containers`, filters by image name or label | Use `--selector`, `--exclude-apps`, `--namespaces`, `--exclude-namespaces` and the `watchtower-k8s/containers` annotation. Positional names are an error. |
| `--scope` for several instances | Not needed: `--namespaces` and the namespaced install |
| `--include-stopped`, `--revive-stopped`, `--include-restarting` | An app scaled to zero stays at zero. An app with no started pods can report `NotRunning`. |
| `--interval`, `WATCHTOWER_POLL_INTERVAL`: seconds, default 86400 | `--interval`, `WATCHTOWER_INTERVAL`: a duration such as `1h`, which is the default |
| `--schedule` with a cron expression, `TZ` | An [update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) for all apps (`WATCHTOWER_WINDOW=22:00-06:00`) or for one app, with `TZ` (new in 0.4). Or `--run-once` in a CronJob, which has a `timeZone` field. |
| `--container-schedules` and a schedule label | The update window of the app: new images are still found every hour, only the update waits |
| `--run-once`, always exit code 0 | `--run-once`, [exit code 1](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#exit-codes) for a failed scan, partial coverage or unfinished work at the deadline |
| `--update-on-start` | Not needed: the first run starts at once |
| `--update-on-container-start` | Left out: a new app is looked at in the next run, and a new image waits for its cooldown |
| `--monitor-only` still pulls the image | `--monitor-only` checks the registry and reports new images without starting an update. [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) can override it once. |
| `--label-take-precedence` | Not needed: the annotation of an app always wins. `watchtower-k8s/monitor-only: "false"` updates an app although the controller runs with `--monitor-only` (new in 0.4). |
| `--image-signature-policy`, `--require-image-signature` | An admission policy of your cluster checks signatures, and is asked before an update (new in 0.4), see [Signatures of your images](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) |
| `--no-pull` | Left out: the registry decides what is new |
| Images with a digest are skipped silently | A digest you set stays in place. See [`DigestPinned`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#reasons-and-codes) for when the controller reports it. |
| `--cooldown-delay`: off by default, counts from the build time written in the image | `--cooldown`: 24 hours by default, counts from when the controller first saw the content |
| Settings for the platform used by the cooldown | `--platforms`; every comparison is per platform |
| `--rolling-restart` | Not needed: the update strategy, readiness probes and `minReadySeconds` of the app do this |
| Puts the old container back when the new one cannot start | Automatic rollback is on by default for Deployments and DaemonSets. It needs the old digest and a safe way back. [StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery) needs a separate opt-in. |
| `--stop-timeout`, stop signal label | Not needed: `terminationGracePeriodSeconds` and `preStop` in the pod |
| `--no-restart` | `--monitor-only`, or `--dry-run` for the log only |
| `--cleanup`, `--remove-volumes`, disk space checks | Not needed: the kubelet deletes unused images and guards the disk, see [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#do-old-images-fill-up-my-nodes) |
| Dependencies between containers | Containers of one pod roll together. `--max-rollouts` defaults to one. An ordered [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) counts as one rollout. |
| Lifecycle hooks | Left out: they would need the right to run commands in your pods. Use init containers and the hooks of the pod. |
| `copy-file` label | Not needed: use a ConfigMap, Secret or volume |
| Compose jobs are not touched | Jobs stay untouched. [Opt in to CronJob updates](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs) to manage the template for future runs, including cooldown and rollback. |
| Updates itself | Only when you ask for it. The manifest of a release names one version by its digest, so a standard install never changes by itself. With a moving tag such as `latest` in its own Deployment it follows its own image like any other app: see [Install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself) for the price. |
| Builds images from Git | Left out: use a CI system |
| Versions and changelog links in messages | Messages can include old and new versions and a source link from the image metadata. |
| `REPO_USER` and `REPO_PASS` for every registry | Left out on purpose: credentials belong to one registry |
| `config.json`, credential helpers | `--auth-file` or `--pull-secrets`; no helpers |
| `--registry-tls-skip` | Left out: `--ca-file`, or `--insecure-registries` for named hosts, without credentials |
| `--registry-tls-min-version` | Always TLS 1.2 or newer |
| Mirrors from the Docker daemon | `--registry-endpoints`; the settings of the nodes cannot be seen from inside the cluster |
| Any registry address is allowed | Private addresses only for `--private-registries`, `--insecure-registries` and `--registry-endpoints` |
| Credentials go to every token service a registry names | Only to the known ones and those in `--realm-allow` |
| `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` | [Proxy settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy) cover registries, the webhook and OTLP. The Kubernetes API always uses a direct connection. |
| `--warn-on-head-failure` | Not needed: `CheckFailed` after 3 failed runs in a row |
| Notification URLs for many services, templates, levels, host name in the title | One webhook with a fixed format (`--notify-url-file`, `--notify-format`); for chat services and e-mail see [Chat, e-mail and collectors](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#chat-e-mail-and-collectors). New in 0.4: `--notify-on=failures` for failures only, and `--cluster-name` for the name of the cluster. Nothing is sent when there is no news or at a start. |
| HTTP API to trigger updates and read the inventory, with a token | Use workload labels through the Kubernetes API. [Check now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#registry-notifications) keeps the update rules. [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) allows a one-time override. Read the state annotation and Events for status. |
| `/v1/metrics` with a token | Push metrics to an OTLP collector with `WATCHTOWER_METRICS_URL` |
| `watchtower_containers_scanned`, `_updated`, `_failed`, `watchtower_scans_total` | The same names, plus our own. The metrics about Docker do not exist. |
| `/livez`, `/readyz`, `/startupz`, `--health-check` | Kubernetes exec probes with `--probe=live` and `--probe=ready` |
| `--log-level` from `panic` to `trace`, several log formats | `debug`, `info`, `warn`, `error`; `--log-format` is `text` or `json` (new in 0.4) |
| Options for the Docker connection | Not needed: the ServiceAccount and RBAC |
| Exit codes 0 and 1 | 0, 1 and 2 (a mistake in the settings) |
