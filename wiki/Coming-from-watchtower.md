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
| Images with a digest are skipped silently | Left alone as `DigestPinned` until you take the digest out: a digest that you type is yours. The controller writes none itself, so the image field keeps your tag; only a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) that goes back after a failed update gets one. |
| `--cooldown-delay`: off by default, counts from the build time written in the image | `--cooldown`: 24 hours by default, counts from when the controller first saw the content |
| Settings for the platform used by the cooldown | `--platforms`; every comparison is per platform |
| `--rolling-restart` | Not needed: the update strategy, readiness probes and `minReadySeconds` of the app do this |
| Puts the old container back when the new one cannot start | Kubernetes keeps old pods until new ones are ready, as far as the update strategy allows. Reported as `UpdateFailed`, with the command that goes back. |
| `--stop-timeout`, stop signal label | Not needed: `terminationGracePeriodSeconds` and `preStop` in the pod |
| `--no-restart` | `--monitor-only`, or `--dry-run` for the log only |
| `--cleanup`, `--remove-volumes`, disk space checks | Not needed: the kubelet deletes unused images and guards the disk, see [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#do-old-images-fill-up-my-nodes) |
| Dependencies between containers | Containers of one pod roll together; there is no order between apps, but only one is updated at a time |
| Lifecycle hooks | Left out: they would need the right to run commands in your pods. Use init containers and the hooks of the pod. |
| `copy-file` label | Not needed: use a ConfigMap, Secret or volume |
| Compose jobs are not touched | Jobs and CronJobs are not followed; with the pull policy `Always` each run pulls the tag anyway |
| Updates itself | Only when you ask for it. The manifest of a release names one version by its digest, so a standard install never changes by itself. With a moving tag such as `latest` in its own Deployment it follows its own image like any other app: see [Install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself) for the price. |
| Builds images from Git | Left out: use a CI system |
| Changelog links | Left out: `UpdateAvailable` has the old and new digest |
| `REPO_USER` and `REPO_PASS` for every registry | Left out on purpose: credentials belong to one registry |
| `config.json`, credential helpers | `--auth-file` or `--pull-secrets`; no helpers |
| `--registry-tls-skip` | Left out: `--ca-file`, or `--insecure-registries` for named hosts, without credentials |
| `--registry-tls-min-version` | Always TLS 1.2 or newer |
| Mirrors from the Docker daemon | `--registry-endpoints`; the settings of the nodes cannot be seen from inside the cluster |
| Any registry address is allowed | Private addresses only for `--private-registries`, `--insecure-registries` and `--registry-endpoints` |
| Credentials go to every token service a registry names | Only to the known ones and those in `--realm-allow` |
| `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` | Not read, see [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy) |
| `--warn-on-head-failure` | Not needed: `CheckFailed` after 3 failed runs in a row |
| Notification URLs for many services, templates, levels, host name in the title | One webhook with a fixed format (`--notify-url-file`, `--notify-format`); nothing is sent when there is no news or at a start |
| HTTP API to trigger updates and read the inventory, with a token | Left out: a remote trigger is a risk in a cluster. To run now, restart the controller. |
| `/v1/metrics` with a token | `/metrics` without a token, only inside its own pod until you open it |
| `watchtower_containers_scanned`, `_updated`, `_failed`, `watchtower_scans_total` | The same names, plus our own. The metrics about Docker do not exist. |
| `/livez`, `/readyz`, `/startupz`, `--health-check` | `/livez` (also `/healthz`), `/readyz` and `--probe` |
| `--log-level` from `panic` to `trace`, several log formats | `debug`, `info`, `warn`, `error`; one format on standard output |
| Options for the Docker connection | Not needed: the ServiceAccount and RBAC |
| Exit codes 0 and 1 | 0, 1 and 2 (a mistake in the settings) |
