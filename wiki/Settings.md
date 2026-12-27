Annotations on the workload are for one app, flags and variables of the controller for all apps. With `install.yaml` you need none of them to start.

## Annotations

They belong on the Deployment, StatefulSet or DaemonSet itself and are read in every run. When a chart can only set annotations on the pods, they work in the pod template as well; the one on the workload wins. Nothing is read from the image, so its publisher cannot change how it is rolled.

| Annotation | Values | Meaning |
| --- | --- | --- |
| `watchtower-k8s/enable` | `"true"`, `"false"` | `"false"`: leave this app alone. `"true"`: update it also when it is a StatefulSet or a DNS server, or when the controller runs with `--all=false`. |
| `watchtower-k8s/monitor-only` | `"true"`, `"false"` | Report new images, never update. It is on when the flag or the annotation says so. The cooldown runs meanwhile: when you switch this off, a new image that was found more than a day ago is used in the next run. |
| `watchtower-k8s/containers` | container names, separated by commas | Follow [only these containers](#only-some-containers). Default: all containers and init containers. |
| `watchtower-k8s/cooldown` | `0` to `720h` | Use this cooldown instead of `--cooldown`. |
| `watchtower-k8s/group` | `kind/name`, separated by commas | Update this app together with others, as [one group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups). |
| `watchtower-k8s/group-witness` | `kind/name`, separated by commas | Apps that must stay up while the group is updated. |
| `watchtower-k8s/group-rollback` | `"true"`, `"false"` | `"false"`: the group does not go back by itself after a failed update. |

In YAML, put the values in quotes: `watchtower-k8s/enable: "false"`.

`enable: "false"` and `monitor-only: "true"` stop the controller for that app. They do not hold the app on its image. A pod that starts for another reason takes what the tag names at that moment (`Always`), or what its node has under the tag (`IfNotPresent`). The tag belongs to the node, not to the app: two apps with the same image and tag on one node share it, so the update of one moves it for the other, and a pod that moves to another node starts what that node has. To hold an app on exactly one image, write the digest of that image into its image field, for example with `kubectl set image -n default deployment/web web=nginx:1.27@sha256:...`. A digest that you type is yours: the controller leaves that container alone (`DigestPinned`) until you take the digest out.

The controller writes two annotations itself: `watchtower-k8s/state` on the workload and `watchtower-k8s/restartedAt` on the pod template. Do not edit them. It writes nothing else, and the image field stays as you wrote it. A [group](https://github.com/Paulus1337/Watchtower-K8s/wiki/Groups) has two exceptions: the digests of its way back, and `minReadySeconds` of a DaemonSet on several nodes while its first node is updated. What 0.1 and 0.2 wrote is taken away again: the annotation `watchtower-k8s/images` on the pod template at the next update of the app, and the digest behind the tag of a container with `IfNotPresent` at the next update of that container.

### Only some containers

- A container that you leave out and that has `imagePullPolicy: Always` still gets what its tag points to whenever a pod is replaced, without a wait and without a pull before it. When you do not want that, pin it by digest.
- One with `IfNotPresent` that you leave out starts what its node has under the tag, also at a restart that the controller makes for another container. That is the same image until something moves the tag on that node, such as the update of another container or app with the same image and tag. To keep it on one image, pin it by digest. A digest that 0.1 or 0.2 wrote behind its tag stays there for as long as you leave the container out.

## Flags and variables

Every setting is a flag and an environment variable; the flag wins. With the release manifest, a variable is the easiest way:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_COOLDOWN=48h WATCHTOWER_INTERVAL=6h
```

| Flag | Variable | Default | Meaning |
| --- | --- | --- | --- |
| `--interval` | `WATCHTOWER_INTERVAL` | `1h` | Time between two runs, `1m` to `8760h`. Up to 10% is added at random. |
| `--run-once` | `WATCHTOWER_RUN_ONCE` | `false` | Do one run, finish its updates and exit. |
| `--all` | `WATCHTOWER_ALL` | `true` | Follow every app that is not annotated `enable: "false"`. With `--all=false` only apps with `enable: "true"` are followed. |
| `--namespaces` | `WATCHTOWER_NAMESPACES` | empty | Look only in these namespaces. Empty means all. A name in which no app is found is logged once as `namespace without apps`. |
| `--system-namespaces` | `WATCHTOWER_SYSTEM_NAMESPACES` | `false` | Follow the core apps in `kube-system`, `kube-public` and `kube-node-lease` too, see [Questions and limits](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#can-it-update-the-core-apps-of-the-cluster). Not used when `--namespaces` is set. |
| `--exclude-namespaces` | `WATCHTOWER_EXCLUDE_NAMESPACES` | `kube-system,kube-public,kube-node-lease` | Leave these namespaces out as well: a value of your own is added to these three. With `--system-namespaces` only your own are left out. Not used when `--namespaces` is set. |
| `--monitor-only` | `WATCHTOWER_MONITOR_ONLY` | `false` | Report new images, never update. |
| `--dry-run` | `WATCHTOWER_DRY_RUN` | `false` | Change nothing in the cluster and send nothing: no annotation, rollout, Event or webhook. The log says what would be updated, and the `summary` line after it counts such an app as `current`. |
| `--cooldown` | `WATCHTOWER_COOLDOWN` | `24h` | How long a new image waits before it is used, `0` to `720h`. |
| `--pull-first` | `WATCHTOWER_PULL_FIRST` | `true` | Have the nodes pull the new image before anything is restarted. For an app with `IfNotPresent` they pull its tag as well, which is how such an app gets a new image at all. With `false`, apps with `IfNotPresent` are not updated (`PullNeeded`), apps with `Always` are restarted without that pull, and DNS servers are only reported. |
| `--max-rollouts` | `WATCHTOWER_MAX_ROLLOUTS` | `1` | How many apps may be updated at the same time, 1 to 100. |
| `--rollout-timeout` | `WATCHTOWER_ROLLOUT_TIMEOUT` | `30m` | Report an update as failed after this time, `1m` to `8760h`. The pull before it gets at least 10 minutes, and large apps get more, see [How it works](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#the-steps-in-detail). |
| `--platforms` | `WATCHTOWER_PLATFORMS` | `auto` | `auto` reads the platforms from the nodes. Or a list such as `linux/amd64,linux/arm64`: use one when all nodes of a platform are away at times. |
| `--pull-secrets` | `WATCHTOWER_PULL_SECRETS` | `false` | Use the image pull secrets of the pods of followed apps. |
| `--auth-file` | `WATCHTOWER_AUTH_FILE` | empty | A file in the docker config format with registry credentials. |
| `--ca-file` | `WATCHTOWER_CA_FILE` | empty | A PEM file with extra CA certificates for registries and the webhook. |
| `--insecure-registries` | `WATCHTOWER_INSECURE_REGISTRIES` | empty | Image hosts to reach over plain HTTP, never with credentials. |
| `--private-registries` | `WATCHTOWER_PRIVATE_REGISTRIES` | empty | Image hosts that may have a private address. |
| `--registry-endpoints` | `WATCHTOWER_REGISTRY_ENDPOINTS` | empty | `host=url` pairs: reach the image host `host` at `url`. |
| `--realm-allow` | `WATCHTOWER_REALM_ALLOW` | empty | `registryhost=realmhost` pairs: the token service `realmhost` may get the credentials of `registryhost`. |
| `--notify-url-file` | `WATCHTOWER_NOTIFY_URL_FILE` | empty | A file with the URL of the webhook. |
| `--notify-format` | `WATCHTOWER_NOTIFY_FORMAT` | `json` | `json` or `text`. |
| `--listen` | `WATCHTOWER_LISTEN` | `127.0.0.1:8080` | Where the program answers its own probes and shows its metrics: `:port`, or an IP address with a port. The default exists only inside the pod, so no port is open. `:8080` would open it to the cluster, see [Metrics](https://github.com/Paulus1337/Watchtower-K8s/wiki/Notifications-and-metrics#metrics). Empty turns it off, and the probes of the manifest then check nothing. Set the variable and not the flag, because the probes read it too. |
| `--probe` | none | | For the probes of the manifest: ask the running controller in the same container, print its answer and exit. `live` asks `/livez`, `ready` asks `/readyz`. The only variable it reads is `WATCHTOWER_LISTEN`. |
| `--log-level` | `WATCHTOWER_LOG_LEVEL` | `info` | `debug`, `info`, `warn` or `error`. |
| `--version` | none | | Print the version and exit. |

- **Writing flags**: `--name=value`. A flag that is true or false may stand alone: `--monitor-only` is `--monitor-only=true`. Lists are separated by commas.
- **Durations** are whole numbers with a unit: `s`, `m`, `h`, `d` (24 hours) or `w` (7 days), also combined, such as `90s`, `1h30m` or `7d`. Only `0` needs no unit.
- **Mistakes stop the program**: an unknown flag or a value that is not valid gives one line in the log and exit code 2. An empty variable counts as given.
- **Unknown variables** that start with `WATCHTOWER_` do not stop it; their names, never their values, are logged once in the line `variables ignored`.

## Settings that need a file

`--auth-file`, `--ca-file` and `--notify-url-file` name files, so that secrets are never in a flag or variable. Put them in a Secret and mount it. Leave out what you do not use.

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

The auth file and the webhook URL are read again in every run. Restart the controller after a change of the CA file.

## Exit codes

| Exit code | Meaning |
| --- | --- |
| 0 | Stopped by a signal, `--version`, a `--probe` with a good answer, or a `--run-once` run that could read every namespace. |
| 1 | The cluster configuration, the CA file or the port of the listener could not be used, the system gave no random numbers, the nodes may not be listed with `--platforms=auto`, a `--probe` got no good answer, or a `--run-once` run could not read the cluster or one of its namespaces. |
| 2 | A mistake in a flag or variable. |

When a run cannot read the cluster, the controller stays up and tries again after 1, 2, 4 and so on minutes, at most the interval.
