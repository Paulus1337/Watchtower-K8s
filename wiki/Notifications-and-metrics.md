## Events

Events are on the app: `kubectl describe deployment web`, or `kubectl get events`. Kubernetes keeps them for one hour by default, MicroK8s for 5 minutes, so use the state annotation or the log for older news. At most 20 per namespace and run are made, and 20 more for failures; the log has the rest.

| Reason | Type | When |
| --- | --- | --- |
| `UpdateAvailable` | Normal | A new image was found, with the old and new digest and the time it can be used. When the old one was [loaded by hand](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#what-about-images-that-i-load-on-a-node-myself), its image ID stands in the place of a digest. |
| `Updating` | Normal | The pods are being replaced. |
| `Updated` | Normal | The rollout finished, and the pods stay up with the new image. When there is an older image to go back to, the message ends with the command for it. |
| `UpdateUnverified` | Warning | The rollout finished, but not every pod is known to run the new image. With `IfNotPresent` the message names the pods that started another image, which their node had under the tag, for example because that node had no pod of the app when the tag was pulled: the nodes then pull the tag once more and the app is restarted again, at once the first time and later at most once a week. With `Always`, usually the nodes pull through a mirror or cache that is behind, and the app is not restarted again for this image. Or the app was scaled to 0 before its new pods could be checked. |
| `UpdateFailed` | Warning | The image or its tag could not be pulled on a node, a node got another image for the tag than the registry names, the cluster refused the update, or the rollout failed, took too long or was superseded. After a rollout that failed, the message ends with the command that goes back. |
| `UpdateRolledBack` | Warning | An update of a [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) failed, and this member runs its old image again, held by a digest until the next new release. |
| `RollbackFailed` | Warning | A group did not come back to its old images in time. The message has the commands to try by hand. |
| `Skipped` | Warning | Something keeps the app from being followed or updated, with [the codes that say what](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#reasons-and-codes). |

The pull containers also make the Events `Pulling`, `Pulled` and sometimes `Failed` of the kubelet on the pods. They are listed by `kubectl describe pod` under `Ephemeral Containers`, always as failed to start, which is right: they are only there for the pull. An app with `IfNotPresent` gets up to two of them on each of its nodes for every try of a new image, one for the image and one for its tag. They are gone when the pod is replaced. From Kubernetes 1.38 on the kubelet also counts such a start in its own metrics `kubelet_sync_result_errors_total` and `kubelet_pod_worker_errors_total`.

## Log

One line per report, with `key=value` pairs, on standard output. The digests are shortened here:

```text
time=2026-12-19T10:00:00Z level=info msg=started version=0.3.0 listen=127.0.0.1:8080 interval=1h run_once=false all=true exclude_namespaces=kube-system,kube-public,kube-node-lease monitor_only=false dry_run=false cooldown=24h pull_first=true max_rollouts=1 rollout_timeout=30m platforms=auto pull_secrets=false auth_file=false ca_file=false notify=false log_level=info
time=2026-12-19T10:00:01Z level=info msg=UpdateAvailable kind=Deployment namespace=default name=web container=app image=ghcr.io/example/app:stable old=sha256:1111... new=sha256:2222... text="app: ghcr.io/example/app:stable sha256:1111... to sha256:2222..., eligible at 2026-12-20T10:00:01Z"
time=2026-12-19T10:00:01Z level=warn msg=lookup image=registry.example.com/team/api:stable result=Unauthorized detail="HEAD registry.example.com: status 401"
time=2026-12-19T10:00:01Z level=info msg=summary workloads=12 containers=15 current=13 pending=1 available=0 held=1 pulling=0 rolling=0 failed=0 unverified=0
time=2026-12-20T10:32:12Z level=info msg=Updating kind=Deployment namespace=default name=web text="app=sha256:2222..."
time=2026-12-20T10:34:13Z level=info msg=Updated kind=Deployment namespace=default name=web text="app; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111..."
time=2026-12-21T04:10:40Z level=warn msg=UpdateFailed kind=Deployment namespace=default name=blog text="the progress deadline was exceeded; to go back: kubectl set image -n default deployment/blog php=docker.io/example/blog:2@sha256:3333..."
```

`listen` in the first line is an address inside the pod, not an open port. `debug` adds a line for every registry check that worked, for every pull that was asked for, and the codes that were reported before.

## Webhook

There is one generic webhook and nothing else: no built-in e-mail or chat services and no templates. The URL is often a secret, so it is read from a file: see [Settings that need a file](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#settings-that-need-a-file).

- The URL may be `http` or `https` and may have a private address. Use `https` for everything outside the cluster.
- End the name of a receiver inside the cluster with `.svc`, as in `ntfy.tools.svc`: `ntfy.tools` alone may also be a host on the internet.
- A run with news sends one POST; a run without news sends nothing. A failed POST is logged and counted, not repeated.
- When the file with the URL cannot be used (it is missing, or it does not hold one http or https URL), a run without news says `webhook not ready` in the log, and a run with news says `webhook not sent` with the same cause.
- With `--notify-format=text` the body is only the text, which suits ntfy, for example. Otherwise it is JSON, formatted here for reading and with a shortened digest:

```json
{
  "version": 1,
  "title": "watchtower-k8s",
  "text": "Updated Deployment default/web: app; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
  "message": "Updated Deployment default/web: app; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
  "content": "Updated Deployment default/web: app; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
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
      "text": "app; to go back: kubectl set image -n default deployment/web app=ghcr.io/example/app:stable@sha256:1111...",
      "time": "2026-12-20T10:34:13Z"
    }
  ]
}
```

`text`, `message` and `content` have the same lines, one per event, because receivers look for different names. The fields `container`, `image`, `old` and `new` are filled for `UpdateAvailable`.

A message has at most 20 events per namespace: first one of each namespace, then the others, with failures before the rest. What does not fit is counted in a last line `and N more`. `text` and `message` hold about 16 KB, `content` 2000 characters and the `text` format 4000, because Discord and ntfy take no more.

## Metrics

`/metrics`, in the Prometheus text format. No metric has the name of an app, image or host in it.

**No port is open for it**: the program answers only inside its own pod ([details](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#what-can-reach-it)). To look at the metrics on your own computer, at `http://127.0.0.1:8080/metrics`, for as long as this command runs:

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

### Open the port for Prometheus

First let the program answer on the network of the cluster:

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

## Health

| Path | Answers 200 when |
| --- | --- |
| `/healthz`, `/livez` | the last run ended, or the current one made progress, within 2 times the interval plus 15 minutes |
| `/readyz` | a run could read the cluster since the start |

The probes of the manifest do not come over the network: Kubernetes starts the program a second time in the container, with `--probe=live` or `--probe=ready`, and that asks the listener. The listener answers GET requests only, over plain HTTP, without a login. It serves nothing secret and logs nothing about who asks.
