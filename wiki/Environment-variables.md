Use environment variables on the controller Deployment to set controller defaults. With `install.yaml` you
need none of them to start. For one app, use
[annotations](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations) on the workload.

## Set one, see them, take one back

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_COOLDOWN=48h
kubectl set env deployment/watchtower-k8s -n watchtower-k8s --list
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_COOLDOWN-
```

The first line sets a variable, the second shows what is set, the third takes one back. Each change starts the controller again with the new settings. In a manifest that you keep in Git it is the same list:

```yaml
spec:
  template:
    spec:
      containers:
        - name: watchtower-k8s
          env:
            - name: WATCHTOWER_COOLDOWN
              value: "48h"
```

## I want to ...

| I want to | Set |
| --- | --- |
| preview changes without writing state, changing apps or sending notifications or telemetry | `WATCHTOWER_DRY_RUN=true` |
| report available images by default and allow one-time requests or app overrides | `WATCHTOWER_MONITOR_ONLY=true` |
| require health probes unless the app opts in explicitly | `WATCHTOWER_REQUIRE_PROBES=true` |
| update StatefulSets too | `WATCHTOWER_STATEFULSETS=true`, after [a backup](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#the-first-day) |
| manage images for future scheduled runs | `WATCHTOWER_CRONJOBS=true` with [CronJob permissions](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#optional-cronjob-access) |
| schedule ordinary updates at night | `WATCHTOWER_WINDOW=22:00-06:00` and your time zone, `TZ=Europe/Amsterdam` |
| wait longer before a new image is used, or not at all | `WATCHTOWER_COOLDOWN=72h`, `WATCHTOWER_COOLDOWN=0` |
| look for new images more often | `WATCHTOWER_INTERVAL=15m` |
| look only in some namespaces | `WATCHTOWER_NAMESPACES=shop,blog` |
| update only the apps that have a label | `WATCHTOWER_SELECTOR=team=web` |
| leave one app alone without touching it | `WATCHTOWER_EXCLUDE_APPS=shop/db` |
| get a message when a run has news | `WATCHTOWER_NOTIFY_URL` [from a Secret](#from-a-secret), see [Webhook](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#webhook) |
| see at once that the messages arrive | `WATCHTOWER_NOTIFY_START=true` |
| follow images of a private registry | `WATCHTOWER_AUTH` [from a Secret](#from-a-secret), or the other ways in [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries) |
| set the platforms for ordinary scans without listing Nodes | `WATCHTOWER_PLATFORMS=linux/amd64,linux/arm64` for a cluster using both platforms |
| use a Role that grants patch only for specific workload names | `WATCHTOWER_TRY_PATCH=true` after [checking the named grant](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#patch-permissions) |
| see more in the log | `WATCHTOWER_LOG_LEVEL=debug` |

## From a Secret

Treat `WATCHTOWER_NOTIFY_URL`, `WATCHTOWER_AUTH`, `WATCHTOWER_CA` and the three optional OTLP URLs as secrets. A value in the Deployment is visible to anyone who can read it. Put private values in a Secret and let Kubernetes provide them to the container.

```sh
kubectl create secret generic watchtower-k8s-env -n watchtower-k8s \
  --from-literal=WATCHTOWER_NOTIFY_URL=https://hooks.example/your-token \
  --from-file=WATCHTOWER_AUTH=config.json
kubectl set env deployment/watchtower-k8s -n watchtower-k8s --from=secret/watchtower-k8s-env
```

- The second command makes one variable of each key of the Secret, with a reference to the Secret in place of the value. Leave out what you do not use.
- Any tool that makes Secrets serves: External Secrets, Sealed Secrets, SOPS, or the operator of your vault. The controller needs no right to read Secrets for this.
- The values are read at the start. After a change of the Secret, start the controller again: `kubectl rollout restart deployment/watchtower-k8s -n watchtower-k8s`.
- For credentials that change by themselves (Amazon ECR gives a login for 12 hours) or that a tool renews, mount [a file](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#settings-that-need-a-file) instead: the auth file and the file with the webhook URL are read again in every run.
- Watchtower keeps these values out of the log, including error messages.

## For all apps, or for one app

| For all apps | For one app, as an annotation |
| --- | --- |
| `WATCHTOWER_ALL=false`: only apps that ask for it | `watchtower-k8s/enable: "true"` or `"false"` |
| `WATCHTOWER_EXCLUDE_APPS=shop/db`: not this app | `watchtower-k8s/enable: "false"` |
| `WATCHTOWER_STATEFULSETS=true` | `watchtower-k8s/enable: "true"` on a StatefulSet |
| `WATCHTOWER_REQUIRE_PROBES=true` | `watchtower-k8s/enable: "true"` on an app without a probe says yes for that app |
| `WATCHTOWER_ROLLBACK=false` disables the default for apps and groups | `watchtower-k8s/rollback: "true"` or `"false"` |
| `WATCHTOWER_MONITOR_ONLY=true` | `watchtower-k8s/monitor-only: "true"` or `"false"` |
| `WATCHTOWER_COOLDOWN=48h` | `watchtower-k8s/cooldown: "48h"` |
| `WATCHTOWER_WINDOW=22:00-06:00` | `watchtower-k8s/window: "22:00-06:00"` |

An app annotation can override a matching default. The namespace and label filters still apply.
`WATCHTOWER_EXCLUDE_APPS` and `WATCHTOWER_DRY_RUN` take priority. `enable: "true"` also opts in a StatefulSet,
a DNS server or an app without a required probe.

[Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) can skip monitor-only,
the cooldown and the update window once for an app or its group. A push notification using `check-now`
keeps these rules. Neither label grants permission to evict a StatefulSet pod.

## All variables

The Flag column shows which settings also accept a command-line flag. The flag wins. In the namespaced install, edit the namespace and platform arguments and check the matching Role and RoleBinding. Environment variables cannot replace those arguments. See [Flags](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#flags-and-variables).

### What is updated

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `WATCHTOWER_ALL` | `--all` | `true` | Follow every app that is not annotated `enable: "false"`. With `--all=false` only apps with `enable: "true"` are followed. |
| `WATCHTOWER_CRONJOBS` | `--cronjobs` | `false` | Follow regular and init containers in CronJob templates. Updates and rollback affect future runs only. Existing Jobs keep their original templates. Requires [separate permissions](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#optional-cronjob-access). |
| `WATCHTOWER_REQUIRE_PROBES` | `--require-probes` | `false` | Update an app only when each of its followed containers has a `readinessProbe` or a `startupProbe` (new in 0.4). An app without one is only reported, and the message says what to do: add a probe, or say yes for that app with `enable: "true"`. Kubernetes does the checking while the app restarts; this only asks that the app has told it how. Init containers that end need none. |
| `WATCHTOWER_STATEFULSET_RECOVERY` | `--statefulset-recovery` | `off` | Set to `evict` only for downgrade-safe StatefulSets with a backup. Also requires the [per-app opt-in and separate permissions](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery). |
| `WATCHTOWER_ROLLBACK` | `--rollback` | `true` | A Deployment or DaemonSet can [go back automatically](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#how-an-update-goes) after a failed update. A recovered Ready pod keeps running. A delayed rollback waits for a rollout slot. A StatefulSet normally gets a manual recovery command. Turning rollback off also disables opt-in StatefulSet recovery. With `Always` the registry must still have the old image. The annotation `watchtower-k8s/rollback` decides for one app. A group follows this switch unless it sets `watchtower-k8s/group-rollback`. |
| `WATCHTOWER_STATEFULSETS` | `--statefulsets` | `false` | Update StatefulSets like every other app, also ones that are made later (new in 0.4). Without it a StatefulSet is only reported until it has `enable: "true"`. `enable: "false"` still leaves one alone. Make your backups first, see [Install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#the-first-day). |
| `WATCHTOWER_NAMESPACES` | `--namespaces` | empty | Look only in these namespaces. Empty means all. A name in which no app is found is logged once as `namespace without apps`. |
| `WATCHTOWER_SYSTEM_NAMESPACES` | `--system-namespaces` | `false` | Follow the core apps in `kube-system`, `kube-public` and `kube-node-lease` too, see [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-the-core-apps-of-the-cluster). Not used when `--namespaces` is set. |
| `WATCHTOWER_EXCLUDE_NAMESPACES` | `--exclude-namespaces` | `kube-system,kube-public,kube-node-lease` | Leave these namespaces out as well: a value of your own is added to these three. With `--system-namespaces` only your own are left out. Not used when `--namespaces` is set. |
| `WATCHTOWER_SELECTOR` | `--selector` | empty | Follow only the apps whose labels fit this selector, written as for `kubectl get -l`: `team=web`, `tier in (web, api)`, `!legacy`. The API server does the choosing, so its whole language works, and a selector that it does not take stops the start with its words. The selector matches labels on the Deployment, StatefulSet, DaemonSet or enabled CronJob itself. Give the label to every member of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups), and to the Deployment of Watchtower-K8s when it shall keep updating itself. With a selector `namespace without apps` and `app not found` are not logged. New in 0.4. |
| `WATCHTOWER_EXCLUDE_APPS` | `--exclude-apps` | empty | Leave these apps alone, as if each had the annotation `enable: "false"`: a list of `namespace/name`, such as `shop/db,media/plex`. It is for an app that you cannot or may not annotate, and it wins over an `enable: "true"` on the app. A name that fits no app is logged once as `app not found`. New in 0.4. |
| `WATCHTOWER_MONITOR_ONLY` | `--monitor-only` | `false` | Report new images by default. [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) permits one update. An app with the annotation `watchtower-k8s/monitor-only: "false"` is updated all the same. |
| `WATCHTOWER_TRY_PATCH` | `--try-patch` | `false` | Skip the broad patch permission review for [grants limited to named apps](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#patch-permissions). Kubernetes still authorizes each patch and can refuse it. |
| `WATCHTOWER_ASSUME_REPLICASETS` | `--assume-replicasets` | `false` | [Assume ownership](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#replicaset-access) only after a ReplicaSet read returns 403. Limited to ungrouped Deployments with a nonempty selector. Both `IfNotPresent` and `Always` work. No pod pull secrets in this mode. |
| `WATCHTOWER_DRY_RUN` | `--dry-run` | `false` | Change nothing in the cluster and send nothing: no annotation, rollout, Event, webhook or OTLP export. No annotation of an app overrules it. The log says what would be updated, and the `summary` line after it counts such an app as `current`. |

### When and how

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `WATCHTOWER_INTERVAL` | `--interval` | `1h` | Time between registry scans, `1m` to `8760h`. Up to 10% is added at random. Registry notifications can request a check between scans. Workload and pod status changes can trigger [earlier rollout checks](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#what-starts-the-next-check). |
| `WATCHTOWER_RUN_ONCE` | `--run-once` | `false` | Scan once, follow active updates and exit. [Exit code 1](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#exit-codes) includes degraded coverage and unfinished work at the run deadline. |
| `WATCHTOWER_COOLDOWN` | `--cooldown` | `24h` | How long a new image waits before it is used, `0` to `720h`. |
| `WATCHTOWER_WINDOW` | `--window` | empty | An [update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) for every app that has no `watchtower-k8s/window` of its own, such as `22:00-06:00` (new in 0.4). Empty: at any time. |
| `WATCHTOWER_MAX_ROLLOUTS` | `--max-rollouts` | `1` | How many apps may be updated at the same time by this controller process, 1 to 100. |
| `WATCHTOWER_ROLLOUT_TIMEOUT` | `--rollout-timeout` | `30m` | Report an unfinished rollout after this time, from `1m` to `8760h`. See [How it works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#how-an-update-goes). |
| `WATCHTOWER_PLATFORMS` | `--platforms` | `auto` | Use `auto` to discover platforms from Nodes. If access is denied, Watchtower monitors tags and retries discovery on each full scan. Updates wait until discovery succeeds. A list such as `linux/amd64,linux/arm64` skips Node discovery during ordinary scans. Include every platform your apps may use. StatefulSet eviction still needs a Node health check. |

### Registries and logins

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `WATCHTOWER_PULL_SECRETS` | `--pull-secrets` | `false` | Read [named pull secrets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries#pull-secrets) from verified workload pods. CronJob checks use the controller registry login. |
| `WATCHTOWER_AUTH_FILE` | `--auth-file` | empty | A file in the docker config format with registry credentials. Or give the content itself in `WATCHTOWER_AUTH`. |
| `WATCHTOWER_AUTH` | none | empty | The registry credentials themselves, in the docker config format, [from a Secret](#from-a-secret). Use this or the file, not both. New in 0.4. |
| `WATCHTOWER_CA_FILE` | `--ca-file` | empty | A PEM file with extra CA certificates for registries, the webhook and OTLP collectors. Or give the content itself in `WATCHTOWER_CA`. |
| `WATCHTOWER_CA` | none | empty | The extra CA certificates themselves, as PEM, [from a Secret](#from-a-secret) or a ConfigMap. Use this or the file, not both; more than about 100 KiB of certificates need the file. New in 0.4. |
| `WATCHTOWER_INSECURE_REGISTRIES` | `--insecure-registries` | empty | Image hosts to reach over plain HTTP, never with credentials. |
| `WATCHTOWER_PRIVATE_REGISTRIES` | `--private-registries` | empty | Image hosts that may have a private address. |
| `WATCHTOWER_REGISTRY_ENDPOINTS` | `--registry-endpoints` | empty | `host=url` pairs: reach the image host `host` at `url`. |
| `WATCHTOWER_REALM_ALLOW` | `--realm-allow` | empty | `registryhost=realmhost` pairs: the token service `realmhost` may get the credentials of `registryhost`. |

### Messages

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `WATCHTOWER_NOTIFY_URL_FILE` | `--notify-url-file` | empty | A file with the URL of the webhook. Or give the URL itself from a Secret, in the variable `WATCHTOWER_NOTIFY_URL` (new in 0.4, it has no flag): see [Webhook](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#webhook). |
| `WATCHTOWER_NOTIFY_URL` | none | empty | The URL of the webhook itself, [from a Secret](#from-a-secret). Use this or the file, not both. New in 0.4. |
| `WATCHTOWER_NOTIFY_FORMAT` | `--notify-format` | `json` | `json` or `text`. |
| `WATCHTOWER_NOTIFY_ON` | `--notify-on` | `all` | `all` or `failures` for Warning Events only. |
| `WATCHTOWER_NOTIFY_START` | `--notify-start` | `false` | Send a greeting on the first completed full scan. |
| `WATCHTOWER_CLUSTER_NAME` | `--cluster-name` | empty | Cluster name for webhook messages and OTLP. |

The startup greeting includes the version and app count. With `WATCHTOWER_NOTIFY_START=true` it is sent
even when the webhook only reports warnings and there are none.

With automatic platform detection, Watchtower can use the Cluster API name if the annotated nodes agree.
With a fixed platform list, set `WATCHTOWER_CLUSTER_NAME` yourself to include a name. An explicit name wins.

### Log, metrics and probes

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `WATCHTOWER_LOGS_URL` | none | empty | Full [OTLP/HTTP JSON](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#chat-e-mail-and-collectors) URL for a copy of run logs. |
| `WATCHTOWER_METRICS_URL` | none | empty | Full OTLP/HTTP JSON URL for metrics. |
| `WATCHTOWER_TRACES_URL` | none | empty | Full OTLP/HTTP JSON URL for one trace per full scan. |
| `WATCHTOWER_LOG_LEVEL` | `--log-level` | `info` | `debug`, `info`, `warn` or `error`. |
| `WATCHTOWER_LOG_FORMAT` | `--log-format` | `text` | `text` gives the usual lines, `json` [the same lines as JSON](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#log). In the variable `JSON` or `Text` work too, and any other value there, such as one that watchtower for Docker used, is ignored and named in the line `variables ignored`. New in 0.4. |

### Variables with a common name

These have no flag and are new in 0.4:

| Variable | Meaning |
| --- | --- |
| `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY` | [The proxy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy) for registries, the webhook and OTLP collectors, never for the Kubernetes API. |
| `TZ` | Your time zone, such as `Europe/Amsterdam`, for [update windows](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window). Default: UTC. The times in the log and in messages are always UTC. |

Run [`--doctor`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#check-controller-access) in the controller container to check access. This command has no environment variable.

## Values and mistakes

- **Durations** are whole numbers with a unit: `s`, `m`, `h`, `d` (24 hours) or `w` (7 days), also combined, such as `90s`, `1h30m` or `7d`. Only `0` needs no unit.
- **Lists** use commas. A namespace list with only commas or spaces counts as empty. That restores the default scope. Check this value before deploying a template.
- **Invalid values** such as `yes` for a boolean cause startup to fail with exit code 2. Use `true` or `false`. An empty value is still a value. Remove the variable to restore its default. Empty URLs switch off the corresponding export. The table explains the special handling of log formats. An unknown time zone blocks updates that need a window. The API server checks label selectors. Watchtower checks collector URLs when it tries to send.
- **Unknown variables** beginning with `WATCHTOWER_` usually appear by name in `variables ignored`, up to 16 distinct names. Some Kubernetes Service variables and names derived from command-only flags are silently ignored. Check the startup log and the flags in the manifest.
