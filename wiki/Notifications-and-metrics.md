## Events

Check the app with `kubectl describe deployment web` or `kubectl events --for deployment/web`. For the namespace
in time order use `kubectl get events --sort-by=.metadata.creationTimestamp`. Kubernetes keeps Events for one
hour by default. Some distributions keep them for only a few minutes. Use the state annotation or the log for
older news.

In each pass, Watchtower sends up to 20 Events per namespace for failed, unverified or rolled back updates
and failed rollbacks. It sends up to 20 more for other reports. With `--notify-on=failures`, `Skipped` also
has its own allowance of 20. The log still includes reports beyond these limits at the selected log level.

| Reason | Type | When |
| --- | --- | --- |
| `UpdateAvailable` | Normal | A new image was found, with the old and the new [version](#versions-in-messages) and the time it can be used. |
| `Updating` | Normal | The pods are being replaced. |
| `Updated` | Normal | The rollout finished, and the pods stay up with the new image. When there is an older image to go back to, the message ends with the command for it. |
| `UpdateUnverified` | Warning | The rollout finished, but not every pod is known to run the new image. With `IfNotPresent` the message names the pods that started another image, which their node had under the tag, for example because that node had no pod of the app when the tag was pulled: the nodes then pull the tag once more and the app is restarted again, at once the first time and later at most once a week. With `Always`, usually the nodes pull through a mirror or cache that is behind, and the app is not restarted again for this image. Or the app was scaled to 0 before its new pods could be checked. |
| `UpdateFailed` | Warning | The image or its tag could not be pulled on a node, a node got another image for the tag than the registry names, the cluster or [one of its admission policies](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) refused the update, or the rollout failed, took too long or was superseded. After a rollout that failed, the message says that the app goes back by itself, or it ends with the command that goes back. |
| `UpdateRolledBack` | Warning | An update failed, and the app, or this member of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups), runs its old image again, held by a digest until the next new image. |
| `RollbackFailed` | Warning | The cluster refused the old images, the rollback timed out, or the replacement pods could not confirm the requested images. The controller does not start another rollback. |
| `Skipped` | Warning | Something keeps the app from being followed or updated, with [the codes that say what](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#reasons-and-codes). |

On Kubernetes 1.36 and newer (for apps with `Always` 1.35) the nodes pull through a DaemonSet `watchtower-pull-...` in the namespace `watchtower-k8s`, and the Events of that pull are there: `kubectl get events -n watchtower-k8s`.

Where [pull containers](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#the-pull) are used instead, they make the Events `Pulling`, `Pulled` and sometimes `Failed` of the kubelet on the pods of the app. They are listed by `kubectl describe pod` under `Ephemeral Containers`, always as failed to start, which is right: they are only there for the pull. An app with `IfNotPresent` gets up to two of them on each of its nodes for every try of a new image, one for the image and one for its tag. They are gone when the pod is replaced. From Kubernetes 1.38 on the kubelet also counts such a start in its own metrics `kubelet_sync_result_errors_total` and `kubelet_pod_worker_errors_total`.

### Versions in messages

New in 0.4: a message names versions, such as `app 1.27.3 to 1.27.4`, when both images name one. They do that in their label `org.opencontainers.image.version`, which many publishers set when they build an image. It is what the publisher wrote there, nothing checks it.

The message about a new image and the message about a finished update also end with a link to the source of the image, in brackets, such as `(https://github.com/example/app)`, when the image names one in its label `org.opencontainers.image.source` (new in 0.4). It is read where the version is read and costs no request of its own. A stranger wrote it, so it is only shown when it is a plain `https://` address of at most 200 characters, and what stands behind a `#` or a `?` is cut off. Watchtower-K8s never opens it. The message about an update of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) has no link.

An image inherits both labels from the image that it was built on, unless its publisher sets them. Then the version or the link is that of the base image, an Ubuntu `26.04` for example.

When an image has no such label, both have the same version, or the registry does not answer in time, you see the digests as before. The digests are always in the log and in the JSON of the webhook, as `old` and `new` of `UpdateAvailable`. The image ID of an image that you [loaded by hand](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#what-about-images-that-i-load-on-a-node-myself) stands in the place of its digest.

## Log

One line per report, with `key=value` pairs, on standard output. Log tools know this form as logfmt and read it without a rule: in Loki, for example, `{namespace="watchtower-k8s"} | logfmt | level="warn"` finds the warnings, with the same names and values as below, and Fluent Bit has the parser format `logfmt`. So the one log serves a person and a collector. The digests are shortened here:

```text
time=2026-12-19T10:00:00Z level=info msg=started version=0.4.0-dev.1 interval=1h run_once=false all=true exclude_namespaces=kube-system,kube-public,kube-node-lease monitor_only=false dry_run=false cooldown=24h pull_first=true max_rollouts=1 rollout_timeout=30m platforms=auto pull_secrets=false auth_file=false ca_file=false notify=false log_level=info
time=2026-12-19T10:00:01Z level=info msg=UpdateAvailable kind=Deployment namespace=default name=web container=app image=ghcr.io/example/app:stable old=sha256:1111... new=sha256:2222... text="app: ghcr.io/example/app:stable 1.27.3 to 1.27.4, eligible at 2026-12-20T10:00:01Z"
time=2026-12-19T10:00:01Z level=warn msg=lookup image=registry.example.com/team/api:stable result=Unauthorized detail="HEAD registry.example.com: status 401"
time=2026-12-19T10:00:01Z level=info msg=summary workloads=12 containers=15 current=13 pending=1 available=0 held=1 pulling=0 rolling=0 failed=0 unverified=0
time=2026-12-20T10:32:12Z level=info msg=Updating kind=Deployment namespace=default name=web text="app 1.27.3 to 1.27.4"
time=2026-12-20T10:34:13Z level=info msg=Updated kind=Deployment namespace=default name=web text="app 1.27.3 to 1.27.4; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111..."
time=2026-12-21T04:10:40Z level=warn msg=UpdateFailed kind=Deployment namespace=default name=blog text="the progress deadline was exceeded; to go back: kubectl set image -n default deployment/blog php=docker.io/example/blog:2@sha256:3333..."
```

The `summary` line follows a full scan. OTLP container counts also refresh between scans when Watchtower
checks a rollout or handles a request. Containers in an unreadable namespace can retain earlier counts.

When a required registry check fails, a container that was `current` or had no previous status counts as
`held` for that check. For example, two previously current private images with expired credentials count as
`current=0 held=2`. Look for `result=Unauthorized` in the log or
`watchtower_registry_lookups_total{result="unauthorized"}` in metrics. Other statuses keep their meaning.
Watchtower keeps the last known digests for the next check.

`debug` adds a line for every registry check that worked, for every pull that was asked for, and the codes that were reported before.

**As JSON.** With `--log-format=json` (new in 0.4) every line is one JSON object with the same names and values, for a log tool that wants JSON. It comes instead of the form above, not beside it. All values are text:

```json
{"time":"2026-12-20T10:32:12Z","level":"info","msg":"Updating","kind":"Deployment","namespace":"default","name":"web","text":"app 1.27.3 to 1.27.4"}
```

## Webhook

Watchtower-K8s sends notifications out. To request a check after a push, see [Registry notifications](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#registry-notifications).

There is one generic webhook. For e-mail, chat services and templates, see [Chat, e-mail and collectors](#chat-e-mail-and-collectors). The URL is often a secret, so it comes from a Secret of your cluster, in one of two ways. The short one (new in 0.4) is the variable `WATCHTOWER_NOTIFY_URL`:

```sh
kubectl create secret generic watchtower-k8s-notify -n watchtower-k8s \
  --from-literal=WATCHTOWER_NOTIFY_URL=https://ntfy.example.com/updates
kubectl set env deployment/watchtower-k8s -n watchtower-k8s --from=secret/watchtower-k8s-notify
```

The second command makes the variable point to the Secret, so the URL does not stand in the Deployment. Whatever makes Secrets in your cluster can make this one, such as External Secrets, Sealed Secrets, SOPS or the operator of a vault. Do not type the URL as a plain value into the Deployment: everybody who may read Deployments would see it. The variable is read at the start, so restart the controller after a change of the Secret.

The other way is a file, which is read again in every run and so suits a URL that changes: see [Settings that need a file](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#settings-that-need-a-file). Set one of the two: with both, the controller does not start and says why. The URL is never written to the log.

- The URL may be `http` or `https` and may have a private address. Use `https` for everything outside the cluster.
- End the name of a receiver inside the cluster with `.svc`, as in `ntfy.tools.svc`: `ntfy.tools` alone may also be a host on the internet.
- Each pass with news sends one POST. Watchtower logs and counts failed attempts. After a network error or
  HTTP 408, 429 or 5xx, the next pass at least one minute later can retry. The wait doubles to a maximum of
  64 minutes. Retries stop after about a day. Other responses such as 401 or 404 do not trigger retries.
  The newest eight pending messages stay in memory until sent, dropped or the controller restarts. A lost
  reply can cause a duplicate. With `--run-once` Watchtower never retries.
- `--notify-on=failures` limits the webhook to [Warning Events](#events), including `Skipped` and rollbacks.
- With `--cluster-name=home` every message starts with `Cluster home` and the JSON includes `"cluster":"home"`.
- `WATCHTOWER_NOTIFY_START=true` adds the version and app count on the first completed full scan after startup.
  Even with `--notify-on=failures` and no news, it sends a message such as
  `watchtower-k8s 0.4.0-dev.1 started, 12 apps followed`. Without this setting a quiet run sends nothing.
- **The name without that setting**: Kubernetes itself keeps no name of a cluster that a program could read, so there is no default that fits everybody, and nothing is guessed. One case is covered: Cluster API writes the name of the cluster on every node (the annotation `cluster.x-k8s.io/cluster-name`), and Watchtower-K8s reads the nodes anyway for their platforms. When all nodes that have this annotation name the same cluster, and you set no name, the messages carry that one. It is read again in every full run. With `--platforms=...` the nodes are not read, so there is no name unless you set one. A name that you set always wins.
- When the URL cannot be used (the file is missing, or the file or the variable does not hold one http or https URL), a run without news says `webhook not ready` in the log, and a run with news says `webhook not sent` with the same cause.
- With `--notify-format=text` the body is only the text, which suits ntfy, for example. Otherwise it is JSON, formatted here for reading and with a shortened digest:

```json
{
  "version": 1,
  "title": "watchtower-k8s",
  "cluster": "",
  "text": "Updated Deployment default/web: app 1.27.3 to 1.27.4; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
  "message": "Updated Deployment default/web: app 1.27.3 to 1.27.4; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
  "content": "Updated Deployment default/web: app 1.27.3 to 1.27.4; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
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
      "text": "app 1.27.3 to 1.27.4; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
      "time": "2026-12-20T10:34:13Z"
    }
  ]
}
```

The JSON fields `text` and `message` contain the same summary, up to 16,000 bytes. `content` uses a shorter
2,000-byte limit. The plain text format allows 4,000 bytes. The JSON `events` array follows the longer
summary. The fields `container`, `image`, `old` and `new` are filled for `UpdateAvailable`.

A webhook includes up to 20 events per namespace. It takes one from each namespace first, prioritizing
failures. A final line `and N more` counts omitted events.

## Chat, e-mail and collectors

Use the webhook for chat and e-mail services or a relay. Send logs, metrics and traces to an OpenTelemetry Collector.

**A chat service or e-mail**

- A service that has a webhook of its own and reads plain text or one of the fields `text`, `message` or `content` needs nothing in between: ntfy takes the `text` format and Discord reads `content`. Look up in the documentation of your service which field it reads.
- For every other service, run a small relay in the cluster that receives the webhook and passes it on. [Apprise API](https://github.com/caronc/apprise-api) is one: a single container that listens on port 8000 and knows many services. It reads the field `body`, and its address can say which field of a message that is, for ours `http://apprise.tools.svc:8000/notify/<key>?:text=body`. This is from its README ("Third Party Webhook Support"), not from a test of ours.
- Shoutrrr, which the watchtower for Docker uses, is a library and a command, not a server: it cannot receive the webhook by itself.
- When your log or your metrics already go to Loki, Prometheus or Grafana, their alerts can go to a chat as well.

**OpenTelemetry and other collectors**

Watchtower writes logfmt or JSON to standard output and records Kubernetes Events. Your existing log collector can keep reading standard output.

To push a signal, set its full [OTLP/HTTP JSON](https://opentelemetry.io/docs/specs/otlp/) URL in the Watchtower container. Each is optional. The example uses an in-cluster Collector with the HTTP receiver on port 4318.

| Variable | Example URL | What the Collector gets |
| --- | --- | --- |
| `WATCHTOWER_LOGS_URL` | `http://collector.observability.svc:4318/v1/logs` | A copy of the run's messages at the chosen log level. The message is the body and its fields are attributes. Startup and export warnings stay on standard output. |
| `WATCHTOWER_METRICS_URL` | `http://collector.observability.svc:4318/v1/metrics` | The gauges and cumulative counters listed below. |
| `WATCHTOWER_TRACES_URL` | `http://collector.observability.svc:4318/v1/traces` | One trace per full scan with times for app evaluation and registry lookups. |

Watchtower uses each path as written and ignores `OTEL_EXPORTER_OTLP_ENDPOINT` and other `OTEL_*` variables. Remove a variable or leave it empty to turn its signal off. Probes and dry runs send nothing. An opaque service instance ID separates concurrent writers and changes when the process restarts. Choose one collection path for each signal to avoid duplicate records. Configure authentication, routing to Tempo or another backend and retention in the Collector. Collector URLs with an embedded username or password are refused. Watchtower sends no collector login header. Use HTTPS for sensitive data and a Secret for any private URL.

When tracing is on, only requests to the Kubernetes API carry `traceparent`. An API server with tracing enabled can link its own trace to the request from the ServiceAccount. Use Events and conditions to follow the rollout itself.

After a pass, Watchtower can send up to 128 log records, 128 child spans and the root span. A warning counts excess records. A post over 256 KiB is discarded. Each request has a two-second timeout. The sender runs after update decisions, so a slow destination can delay the next pass. Export errors name the setting and leave the update result unchanged.

A network error or HTTP 429, 502, 503 or 504 schedules a retry after one minute, then two, four and so on, up to 64 minutes between attempts. Retries stop after about a day. A rejected record makes the post count as failed without a retry. A warning with zero rejections counts as success. The reply stays private. The process keeps at most eight batches per signal in memory and replaces a pending metrics sample with the newest one. The oldest batch goes first when the queue fills. A lost reply can cause a duplicate. Pending data is lost on restart. A single run with `--run-once` never retries.

## Metrics

Set `WATCHTOWER_METRICS_URL` to the full metrics endpoint of your OTLP/HTTP JSON receiver. To use Prometheus, let it scrape the metrics exported by your collector. Watchtower serves no HTTP endpoint. No metric has the name of an app, image or host in it.

| Metric | Type | Meaning |
| --- | --- | --- |
| `watchtower_build_info{version}` | gauge | Always 1, with the version. |
| `watchtower_scans_total` | counter | Full scans, including failed scans. |
| `watchtower_scans_failed_total` | counter | Full scans that could not read the cluster or a namespace. |
| `watchtower_last_scan_timestamp_seconds` | gauge | End of the last full scan. |
| `watchtower_scan_duration_seconds` | gauge | Duration of the last full scan. |
| `watchtower_containers_scanned` | gauge | Containers with a tracked status. |
| `watchtower_containers_updated` | gauge | Containers whose rollout started since the last inventory. |
| `watchtower_containers_failed` | gauge | Containers with the status `failed`. |
| `watchtower_containers{status}` | gauge | Latest counts by status, including temporary holds after failed checks. |
| `watchtower_rollouts_total{result}` | counter | Updates: `started`, `completed`, `unverified`, `failed`. |
| `watchtower_registry_lookups_total{result}` | counter | Registry checks: `ok`, `unauthorized`, `not_found`, `rate_limited`, `error`. |
| `watchtower_notify_errors_total` | counter | Failed webhook attempts, including retries. |
| `watchtower_telemetry_errors_total` | counter | Failed OTLP posts, including retries. Appears when export is enabled. |

### Migrating a Prometheus scrape

Remove any old listener argument or environment setting from the deployment configuration. Point the scrape job at your collector and verify that the scan counter advances. Retire only the Service and ingress rule that you created for the old scrape target. Keep the default deny policy.

## Health

Kubernetes runs the same executable in the container with `--probe=live` or `--probe=ready`. Its local Unix socket needs no TCP port or writable volume. A healthy probe exits with 0. A missing, stale or invalid reply fails the probe.

| Probe | Succeeds when |
| --- | --- |
| `live` | The process started or made progress within twice the scan interval plus 15 minutes. |
| `ready` | The controller is live and a full scan has read the cluster at least once. |
