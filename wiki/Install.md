## Quick start

Read [which rights it gets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) first, or take the [namespaced install](#only-a-few-namespaces).

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

That is all. It creates the namespace `watchtower-k8s` with one small pod in it. The first run starts at once, the first update comes after 24 hours at the earliest. See what it found:

```sh
kubectl logs -n watchtower-k8s deployment/watchtower-k8s
kubectl get events -A --field-selector reason=UpdateAvailable
```

**What you need**

- Kubernetes 1.25 or newer, and a Linux node with an amd64 or arm64 CPU. [What was tested](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#which-kubernetes-versions-work)
- A way from that node to your registries. There is [no proxy support](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy).
- A Unix shell such as bash for the commands of this wiki. On Windows, use WSL or Git Bash.
- OpenShift is not tested: by default it refuses the fixed user of the manifest.

## The first day

**Leave one app alone**, here the Deployment `web` in the namespace `default`:

```sh
kubectl annotate deployment web -n default watchtower-k8s/enable=false
```

Do this within the first day for a database that runs as a Deployment, and for every app that you want to back up before an update. Only StatefulSets are left alone by themselves. A tag such as `latest` also moves to the next major version, and going back to the old image does not bring old data back.

**Only report, update nothing**:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_MONITOR_ONLY=true
```

It still writes its state annotation on the apps. `WATCHTOWER_DRY_RUN=true` instead changes nothing in the cluster and only writes the log.

**Try it at once** with an app that you can miss for a moment. Without a cooldown it is updated in the next run, and a restart of the controller starts a run:

```sh
kubectl annotate deployment web -n default watchtower-k8s/cooldown=0
kubectl rollout restart deployment/watchtower-k8s -n watchtower-k8s
```

When its pods run the newest image already, nothing happens. Go back to the default with `kubectl annotate deployment web -n default watchtower-k8s/cooldown-`.

## Update Watchtower-K8s itself

It never updates itself. Apply the `install.yaml` of the next release; settings made with `kubectl set env` survive that. After the [namespaced install](#only-a-few-namespaces) or with a [CronJob](#as-a-cronjob-for-example-only-at-night), change only the image.

## Rights

It may look at your apps and their pods, patch your apps, have running pods pull an image, and write Events: with `install.yaml` in all namespaces, and it may list your nodes then, with the [namespaced install](#only-a-few-namespaces) only in the namespaces you choose. The page [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) has every right with its reason, what it never gets, how to give it less, and how to check it.

## Only a few namespaces

The namespaced install, `install-namespaced.yaml`, creates nothing that is cluster-wide. Its rights end at the namespaces you choose. In those they are [strong](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#what-patch-means).

If you installed `install.yaml` before, take its cluster-wide rights away first, because the other file does not do that. The namespace exists then, so go on with step 2:

```sh
kubectl delete clusterrolebinding,clusterrole watchtower-k8s watchtower-k8s-nodes
```

1. Create the namespace of the controller, with the strictest Pod Security level:

   ```sh
   kubectl create namespace watchtower-k8s
   kubectl label namespace watchtower-k8s pod-security.kubernetes.io/enforce=restricted
   ```
2. Download the file from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases) and replace the example values: the namespace `apps` in the Role, in the RoleBinding and in `--namespaces`, and `--platforms`, which has to be set here (`kubectl get nodes -L kubernetes.io/os,kubernetes.io/arch` shows yours).
3. For more namespaces, repeat the Role and the RoleBinding for each and list all of them in `--namespaces`.
4. `kubectl apply -f install-namespaced.yaml`

For a later release, change only the image, with the command from the release notes. The new file would bring the example values back, and `install.yaml` would give the controller rights and defaults for the whole cluster.

```sh
kubectl set image -n watchtower-k8s deployment/watchtower-k8s watchtower-k8s=ghcr.io/paulus1337/watchtower-k8s:0.2.0
```

## As a CronJob, for example only at night

With `--run-once` the program does one run, finishes the updates of that run and stops. In a CronJob you choose the time.

1. Install one of the variants above and delete its Deployment: `kubectl delete deployment watchtower-k8s -n watchtower-k8s`.
2. Take the `image` line from the release manifest, where it is pinned by digest.
3. The settings of the deleted Deployment do not come along: add yours to `args`. After the namespaced install these are at least its `--namespaces` and `--platforms`, without them every run ends with exit code 1.
4. Apply this. `timeZone` needs Kubernetes 1.27; leave it out before.

```yaml
apiVersion: batch/v1
kind: CronJob
metadata:
  name: watchtower-k8s
  namespace: watchtower-k8s
spec:
  schedule: "0 3 * * *"
  timeZone: Etc/UTC
  concurrencyPolicy: Forbid
  jobTemplate:
    spec:
      backoffLimit: 0
      template:
        spec:
          serviceAccountName: watchtower-k8s
          automountServiceAccountToken: true
          enableServiceLinks: false
          restartPolicy: Never
          affinity:
            nodeAffinity:
              requiredDuringSchedulingIgnoredDuringExecution:
                nodeSelectorTerms:
                  - matchExpressions:
                      - key: kubernetes.io/os
                        operator: In
                        values: [linux]
                      - key: kubernetes.io/arch
                        operator: In
                        values: [amd64, arm64]
          securityContext:
            runAsNonRoot: true
            runAsUser: 65532
            runAsGroup: 65532
            seccompProfile:
              type: RuntimeDefault
          containers:
            - name: watchtower-k8s
              image: ghcr.io/paulus1337/watchtower-k8s:0.2.0
              args:
                - --run-once
                - --cooldown=20h
              resources:
                requests:
                  cpu: 10m
                  memory: 16Mi
                limits:
                  cpu: 200m
                  memory: 128Mi
              securityContext:
                allowPrivilegeEscalation: false
                readOnlyRootFilesystem: true
                capabilities:
                  drop: [ALL]
```

The cooldown is 20 hours on purpose. Two nightly runs are never exactly 24 hours apart, so with `24h` a new image would often wait one more night.

What is different from the Deployment:

- The run ends when every update is finished and nothing waits any more. After 4 times `--rollout-timeout` (2 hours) it starts no other update; the next run goes on.
- `NotSettled` and `CheckFailed` are reported the first time instead of after 3 runs.
- What waits a day after a failure (`Retry`, `NamespaceHalted`) is tried again in the next nightly run, because that day has only 23 hours.
- A wrong registry password is sent once in every run instead of less and less often.
- There are no health paths and no metrics.
- To update Watchtower-K8s itself, put the `image` line of the new release in the CronJob. Applying the whole manifest creates the Deployment again, which then updates apps at any hour; delete it again if you do.

## Uninstall

```sh
kubectl delete -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

This deletes the namespace `watchtower-k8s` with everything in it. Your apps keep running, on the image they run now. The Roles of `rbac-pull-secrets.yaml` and of the namespaced install are in other namespaces; delete them with their own files.

In apps with `IfNotPresent` the digest stays behind the tag, so they stay on that image. Do not just apply the plain tag again: the node may still have an older image under it and would start that one. Apply it together with `imagePullPolicy: Always`, or leave the digest until you change the tag, and remove it then: Kubernetes ignores the tag when there is a digest.

To remove the annotations from all workloads in all namespaces, which restarts nothing:

```sh
kubectl annotate deployments,statefulsets,daemonsets --all -A \
  watchtower-k8s/state- watchtower-k8s/enable- watchtower-k8s/monitor-only- watchtower-k8s/containers- watchtower-k8s/cooldown-
```

The two annotations on the pod templates do no harm. Removing them would restart the pods, so leave them.
