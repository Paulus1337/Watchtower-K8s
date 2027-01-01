Use annotations for one app, flags or environment variables for controller defaults and workload labels for
one-time requests. With `install.yaml` you need none of them to start.

## Annotations

They belong on the Deployment, StatefulSet or DaemonSet itself and are read in every run. When a chart can only set annotations on the pods, most settings also work in the pod template. The workload setting wins. StatefulSet recovery must be set on the workload itself. Give every annotation a value: `kubectl apply` of version 1.32 drops all annotations of an object when one of them has none. `kubectl rollout undo` of a Deployment brings back its annotations of that earlier version too, see [going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version). Nothing is read from the image, so its publisher cannot change how it is rolled.

| Annotation | Values | Meaning |
| --- | --- | --- |
| `watchtower-k8s/enable` | `"true"`, `"false"` | `"false"`: leave this app alone. `"true"`: update it also when it is a StatefulSet or a DNS server, when it has no probe although the controller runs with `--require-probes`, or when the controller runs with `--all=false`. |
| `watchtower-k8s/monitor-only` | `"true"`, `"false"` | `"true"`: report new images unless you request [Update now](#update-now). `"false"`: update this app although the controller runs with `--monitor-only` (new in 0.4). A StatefulSet (without `--statefulsets`) and a DNS server need `watchtower-k8s/enable: "true"` as well. The cooldown runs meanwhile: when you switch this off, a new image that was found more than a day ago is used in the next run. |
| `watchtower-k8s/containers` | container names, separated by commas | Follow [only these containers](#only-some-containers). Default: all containers and init containers. |
| `watchtower-k8s/cooldown` | `0` to `720h` | Use this cooldown instead of `--cooldown`. |
| `watchtower-k8s/window` | such as `02:00-05:00` or `sat,sun 00:00-24:00` | Start updates only in [this window](#an-update-window) (new in 0.4). Default: at any time. |
| `watchtower-k8s/group` | `kind/name`, separated by commas | Update this app together with others, as [one group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups). |
| `watchtower-k8s/group-witness` | `kind/name`, separated by commas | Apps that must stay up while the group is updated. |
| `watchtower-k8s/statefulset-recovery` | `"off"`, `"evict"` | StatefulSet metadata only. Also requires the [controller switch and recovery permissions](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery). |
| `watchtower-k8s/rollback` | `"true"`, `"false"` | Whether this app goes back by itself to the image of before after a failed update (new in 0.4). It wins over `WATCHTOWER_ROLLBACK`, which is `true` unless you change it. |
| `watchtower-k8s/group-rollback` | `"true"`, `"false"` | Whether this group goes back by itself after a failed update. Without it the group follows `WATCHTOWER_ROLLBACK`. |

In YAML, put the values in quotes: `watchtower-k8s/enable: "false"`.

For [managed CronJobs](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs), set `enable`, `monitor-only`, `containers`, `cooldown`, `window` and `rollback` on the CronJob's top-level `metadata.annotations` as needed. Enable `WATCHTOWER_CRONJOBS=true` or `--cronjobs` on the controller. Keep group annotations and one-time request labels off CronJobs. Watchtower uses the scheduled Job result to confirm a new template. Disabling updates leaves existing image pins in place.

`enable: "false"` stops the controller for that app. `monitor-only: "true"` stops automatic updates. Neither setting freezes a moving tag. To hold a specific version, put the digest in your own manifest. Keep existing controller pins if you disable updates.

The controller records `watchtower-k8s/state` on the workload and `watchtower-k8s/restartedAt` on the pod template. It pins updated regular and init container images by digest and removes an accepted request label. A group can also change `minReadySeconds` temporarily during a DaemonSet update. Keep these changes together when [reconciling manifests](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps). The `watchtower-k8s/images` annotation records which pins Watchtower manages on ordinary workloads. The optional Kubernetes 1.36+ admission policy reads `watchtower-k8s/approved` on older templates. New pins work directly in the workload template.

### Invalid workload settings

Put `watchtower-k8s/check-now` and `watchtower-k8s/update-now` in the workload's `metadata.labels`. Set `check-now` to `"true"` or remove it. Put settings in annotations. The state and StatefulSet recovery annotations belong on the workload. Restart and approved-image annotations belong on the pod template.

Watchtower skips the affected workload for a misplaced key, an unknown `watchtower-k8s/` label or a non-string value on a recognized key. The log shows `degraded`, `mode=skipped` and the error. Eviction on a different workload kind or together with `watchtower-k8s/rollback: "false"` also causes a skip. Correct the manifest and check the next scan. Other independent workloads continue.

### An update window

With `watchtower-k8s/window` an update of that app starts only in the hours that you name. `--window` (as a variable `WATCHTOWER_WINDOW`) names such hours for all apps at once; an app with the annotation follows its own, and `00:00-24:00` on one app means at any time for that app. New images are found and reported as always, and the message says when the update can start.

| Value | Open |
| --- | --- |
| `"02:00-05:00"` | every night from 2 to 5 |
| `"mon-fri 22:00-05:00"` | in the nights that begin on Monday to Friday, until 5 in the morning |
| `"sat,sun 00:00-24:00"` | the whole weekend |

- The times are UTC, until you name your time zone, with its summer time: `kubectl set env deployment/watchtower-k8s -n watchtower-k8s TZ=Europe/Amsterdam`. When clocks go back, both occurrences of a repeated local time count. When clocks go forward, a window that starts in the gap opens at the first valid minute if it is still within the window. The clock changes of Morocco during Ramadan are not known.
- The controller wakes up when the first window opens, so a window may be shorter than the interval. An update that did not get its turn before its window closed starts when the window opens the next time.
- An update that has started is finished, also when the window closes meanwhile. An app that is down still waits for the window.
- A [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) waits until the windows of all its members are open at the same time. [Update now](#update-now) skips this wait once for an app or its whole group.
- Update windows govern controller changes. A pod with an unpinned tag and `Always` can pick up a newer image whenever it starts.

### Only some containers

A container outside the selection keeps its image field. If that field names a moving tag without a digest, `Always` can start a different image after another container updates. With `IfNotPresent`, the node may reuse a cached image for the tag. Pin excluded images yourself when you need a specific version.

## Registry notifications

The `check-now` label applies to Deployments, DaemonSets and StatefulSets. CronJobs use scheduled scans.

After a successful push, a CI job or an authenticated webhook receiver can ask Watchtower to check the tag again.

```sh
kubectl label -n shop deployment/web watchtower-k8s/check-now=true --overwrite
```

Set `watchtower-k8s/check-now` to the exact string `"true"` on the workload. Watchtower reads the registry
itself and removes the label when it handles the request. The cooldown, update window, monitor-only setting
and rollback hold still apply. An eligible update can start as usual. The label does not override a hold.

Requests for the same app can merge while the label is present. Leave the label out of GitOps manifests.
A scheduled scan can still find a missed push.

Verify the sender, reject stale or repeated events and match the registry, repository and tag to a fixed target. Never take a Kubernetes target or command from the payload. Give the receiver only `get` and `patch` on that workload and restrict changes to this label with admission policy. See the [access example](#update-now). A webhook receiver needs no access to the controller. Keep `update-now` for an intentional override.

## Update now

Use this request only on a Deployment, DaemonSet or StatefulSet. A CronJob with this label is held until you remove it.

**Any value of `watchtower-k8s/update-now` requests an update, even `"false"` or an empty string.** Leave
the label absent unless you intend to update the app or its whole group once. An accepted request skips
the update window and cooldown, allows one monitor-only update and permits one retry of a rolled-back image.
Groups still wait at least ten minutes after a new candidate appears. The request does not authorize
StatefulSet pod eviction. Normal safety checks still apply. The label cannot override [degraded monitoring](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#read-the-scan-summary) caused by missing permissions or unverifiable ownership.

Keep the label out of continuously applied manifests. Use `enable: "false"` to exclude an app. A label left
on an excluded app can take effect if you enable it later. Once Watchtower saves the request in its state,
removing the label does not cancel it.

For a normal registry push use [Registry notifications](#registry-notifications).

The REST API is [Kubernetes](https://kubernetes.io/docs/reference/using-api/api-concepts/). On a trusted machine run [`kubectl proxy`](https://kubernetes.io/docs/reference/kubectl/generated/kubectl_proxy/) in another terminal for this example and stop it afterwards. It uses your own rights.

```sh
curl -fsS -o /dev/null -X PATCH -H 'Content-Type: application/merge-patch+json' \
  -d '{"metadata":{"labels":{"watchtower-k8s/update-now":"true"}}}' \
  http://127.0.0.1:8001/apis/apps/v1/namespaces/shop/deployments/web
```

An external MCP server can offer that same request for a fixed app and read the result from Events, the state annotation or the JSON log. Give automation its own account. For the PATCH above put this rule in a [Role](https://kubernetes.io/docs/reference/access-authn-authz/rbac/) in `shop` and bind it to that account. [`kubectl label`](https://github.com/kubernetes/kubernetes/blob/v1.32.0/staging/src/k8s.io/kubectl/pkg/cmd/label/label.go#L227-L255) also needs `get` on `web`.

```yaml
rules:
  - apiGroups: ["apps"]
    resources: ["deployments"]
    resourceNames: ["web"]
    verbs: ["patch"]
```

**This still allows the account to change the image or any other writable field of `web`.** Before granting access, restrict that account with a [ValidatingAdmissionPolicy and binding](https://kubernetes.io/docs/reference/access-authn-authz/validating-admission-policy/) that deny every change except setting this label. Test as that account with `?dryRun=All` on the URL. The label alone should pass. The same patch with a second label or a change to `spec.replicas` must fail. If `web` belongs to a group, that one label can request an update of the whole group.

The install file includes no automation Role or validation policy. Test the rules against your own admission policies.

## Flags and variables

Most settings accept both a flag and an environment variable. The flag wins. [Environment variables](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables) lists every public setting, including the six values with no flag.

- **Writing flags**: `--name=value`. A flag that is true or false may stand alone: `--monitor-only` is `--monitor-only=true`. Lists are separated by commas.
- **Invalid input** such as an unknown flag or an invalid boolean stops startup with exit code 2. See [Values and mistakes](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables#values-and-mistakes) for exceptions.
- **Command-only flags** include [`--doctor`](#check-controller-access) to review access, `--version` to print the version and `--probe` for Kubernetes. The probes run in the same container as the controller and check [health](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#health) without a network port.

## Check controller access

Run the command inside the controller container with its ServiceAccount. Your operator account needs permission to run `kubectl exec`. The example uses the standard install.

```sh
kubectl exec -n watchtower-k8s deployment/watchtower-k8s -- /watchtower-k8s --doctor
```

The new process reads the container environment. Repeat any controller flags that affect access, including `--namespaces` and `--platforms` for a namespaced install. It checks the Kubernetes version and asks the API server about permissions with SelfSubjectAccessReviews. With automatic platform detection or StatefulSet eviction enabled, it checks whether it can list Nodes and reports available platforms and runtimes. It warns when a node is deleting, lacks a confirmed Ready condition or reports an unfamiliar runtime or version format. Node status cannot confirm whether a particular image will pull or start. Providing an explicit platform list skips that check when eviction is off. It exits without scanning registries, changing workloads or trying an eviction.

With `--platforms=auto`, a denied Node list review gives a warning. A running controller that receives HTTP 403 while listing Nodes continues to monitor images. It needs Node access or explicit platforms to make updates.

Read `fail` for required checks and `warn` for optional permissions and limitations. Missing watch or broad patch permissions produce warnings. Polling can replace watches and some workloads may only be monitored. Even with `--try-patch`, the diagnostic command reports broad permissions. A successful review cannot confirm named grants, admission decisions or registry access. See [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#patch-permissions) before using `--try-patch` or `--assume-replicasets`. Both default to `false`.

## Settings that need a file

`--auth-file`, `--ca-file` and `--notify-url-file` name files, so that no secret has to stand in the Deployment. Put them in a Secret and mount it. Leave out what you do not use. There is a shorter way without a file and without this patch: the content itself in a variable [from a Secret](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables#from-a-secret) (new in 0.4). The files are the way for credentials that a tool changes by itself.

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

Mount the directory as shown so Kubernetes can refresh the files. Watchtower reads the registry credentials
and webhook URL again on each pass. Restart the controller after changing the CA file. To rotate credentials
through Vault, see [Registries](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries).

## Exit codes

| Exit code | Meaning |
| --- | --- |
| 0 | A successful `--doctor` or `--probe`, `--version`, a normal stop by signal, or a completed `--run-once` without degraded coverage. |
| 1 | A required `--doctor` check or probe failed, or the controller could not start. Also returned by `--run-once` for a failed scan, partial coverage or unfinished work at the run deadline. |
| 2 | A mistake in a flag or variable. |

Check the [coverage fields](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#read-the-scan-summary) and container statuses separately. A completed scan can still report a failed image check. In continuous mode a temporary cluster read failure triggers retries after 1, 2, 4 and then successively longer minutes up to the configured interval.
