## Quick start

Read [which rights it gets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) first, or take the [namespaced install](#only-a-few-namespaces).

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

That is all: no flag, no annotation and no second step. It creates the namespace `watchtower-k8s` with one small pod in it, and from then on your Deployments and DaemonSets are kept on the newest image of their tag, with `imagePullPolicy: IfNotPresent` and with `Always`. The first run starts at once, the first update comes after 24 hours at the earliest. See what it found:

```sh
kubectl logs -n watchtower-k8s deployment/watchtower-k8s
kubectl get events -A --field-selector reason=UpdateAvailable
```

**From Docker Hub instead**: every release also has `install-dockerhub.yaml`, the same file with the image `docker.io/paulus1337/watchtower-k8s` at the same version and digest. The signature, the provenance and the SBOM of the image are on ghcr.io only.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install-dockerhub.yaml
```

**Take the manifest of a release**, as these commands do: it names the image by its digest, so the controller never changes by itself. The files below `deploy/` in the repository name the tag alone, and a controller that is started from them follows its own tag like that of any other app.

**What you need**

- Kubernetes 1.25 or newer, and a Linux node with an amd64 or arm64 CPU. [What was tested](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#which-kubernetes-versions-work)
- A way from that node to your registries. There is [no proxy support](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy).
- Nodes with containerd for your apps with `IfNotPresent` (`kubectl get nodes -o wide` shows the runtime). On nodes with CRI-O or the Docker runtime such apps are reported (`PullNeeded`) and not updated, for now. Apps with `Always` are updated on every runtime.
- A Unix shell such as bash for the commands of this wiki. On Windows, use WSL or Git Bash.
- OpenShift is not tested: by default it refuses the fixed user of the manifest.

## The first day

**Leave one app alone**, here the Deployment `web` in the namespace `default`:

```sh
kubectl annotate deployment web -n default watchtower-k8s/enable=false
```

Do this within the first day for a database that runs as a Deployment, and for every app that you want to back up before an update. Only StatefulSets are left alone by themselves. A tag such as `latest` also moves to the next major version, and going back to the old image does not bring old data back.

The annotation stops the controller, not Kubernetes: a pod that starts for another reason takes what the tag names then (`Always`), or what its node has under the tag (`IfNotPresent`). To hold an app on exactly one image, write the digest of that image behind its tag as well: see [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations).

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

The manifest of a release names one version of the image with its digest, and the controller leaves an image with a digest alone. So a standard install never changes by itself.

**By hand.** Apply the `install.yaml` of the next release; settings made with `kubectl set env` survive that. After the [namespaced install](#only-a-few-namespaces) or with a [CronJob](#as-a-cronjob-for-example-only-at-night), change only the image.

**Coming from 0.1 or 0.2.** Those versions wrote a digest behind the tag of an app with `IfNotPresent`, such as `nginx:1.27@sha256:...`. From 0.3 on the controller writes none:

- A digest of an older version stays until the next update of that container, which puts the plain tag back. Nothing is restarted only for that.
- When you apply your own manifest before that, the digest is gone at once, and the pods start what their nodes have under the tag. If that is not the image of the last update, the controller has the nodes pull the tag and restarts the app once.
- An app with `IfNotPresent` now gets a new image because its nodes pull the tag again. With `--pull-first=false`, or without the right on ephemeral containers, such an app is no longer updated, only reported as `PullNeeded`: see [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access).
- [Going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version) works with the command of the message. `kubectl rollout undo` and your own manifest no longer bring an old image back for an app with `IfNotPresent`.
- Those versions never moved the tag of a node. A node that ran the app before them can still have the image from that time under the tag, and a pod that lands there after the first update starts it. It is [repaired](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#several-nodes-and-ifnotpresent); for an app that is spread over many nodes, `imagePullPolicy: Always` avoids it.
- Where the nodes cannot be made to pull (`PullNeeded`), an app keeps the digest of the older version. Give it `imagePullPolicy: Always`, and the next update takes the digest out. When that image is gone from the registry and no pod can start, the controller restarts the app with the plain tag by itself.
- An app that you took back with the command of a message of version 0.2 keeps that digest now (`DigestPinned`): take it out to have the app updated again. The same holds when your manifest took a digest of those versions out and `kubectl rollout undo` brings it back while its image is the one that runs.

**By itself.** Write a moving tag into the Deployment of the controller, and it follows its own image like any other app: it finds a new release, waits for the cooldown and restarts itself with the new image. `latest` is always the newest release; the tag of a minor version, such as `0.3`, moves with its patch releases only. `imagePullPolicy: Always` is advised with it: with `IfNotPresent` another node can still have an older controller under the tag. This sets both:

```sh
kubectl patch deployment watchtower-k8s -n watchtower-k8s -p '{"spec":{"template":{"spec":{"containers":[{"name":"watchtower-k8s","image":"ghcr.io/paulus1337/watchtower-k8s:latest","imagePullPolicy":"Always"}]}}}}'
```

After the install from Docker Hub, write `docker.io` in place of `ghcr.io`. Then check these:

- A Deployment of 0.2 or older has the annotation `watchtower-k8s/enable: "false"`, and keeps it when only its image was changed. Remove it: `kubectl annotate deployment watchtower-k8s -n watchtower-k8s watchtower-k8s/enable-`
- The namespaced install follows itself only when its own namespace, `watchtower-k8s`, is in `--namespaces` and has the Role and the RoleBinding too.
- With `--all=false` its Deployment needs `watchtower-k8s/enable: "true"`, like every other app.
- A controller that runs as a CronJob is not followed.

An update of the controller shows like that of any app: the Events `UpdateAvailable`, `Updating` and `Updated` are on its Deployment, and the first line of its log names the version that runs.

The price:

- Whoever can push that tag gets the rights of the controller. With `install.yaml` that is the right to patch every workload of the cluster: see [what `patch` means](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#what-patch-means).
- Nothing is verified before the restart. A release that you install by hand can be [verified first](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#verify-a-release-before-you-install-it); an image that comes by itself is not.
- An image that does not start leaves nobody to report it: the old controller is stopped before the new one starts, and no app is updated until you notice.

**Switch it off, or go back** after a version that does not work: apply the `install.yaml` of a [release](https://github.com/Paulus1337/Watchtower-K8s/releases), or after the namespaced install use the `kubectl set image` command of its release notes. Both put a version with its digest back, and the controller leaves that alone.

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
2. Download the file from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases) and replace the example values: the namespace `apps` in the Role, in the RoleBinding and in `--namespaces`, and `--platforms`, which has to be set here (`kubectl get nodes -L kubernetes.io/os,kubernetes.io/arch` shows yours). `install-namespaced-dockerhub.yaml` is the same file with the image from Docker Hub.
3. For more namespaces, repeat the Role and the RoleBinding for each and list all of them in `--namespaces`.
4. `kubectl apply -f install-namespaced.yaml`

For a later release, change only the image, with the command from the release notes. It names the new version with its digest, as here with a shortened digest. After the install from Docker Hub, write `docker.io` in place of `ghcr.io`.

```sh
kubectl set image -n watchtower-k8s deployment/watchtower-k8s watchtower-k8s=ghcr.io/paulus1337/watchtower-k8s:0.3.0@sha256:...
```

Keep the digest: it makes this exactly the image of the release, and the controller never follows an image with a digest, also not its own. The new file would bring the example values back, and `install.yaml` would give the controller rights and defaults for the whole cluster.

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
              image: ghcr.io/paulus1337/watchtower-k8s:0.3.0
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
- What waits a day after a failure (`Retry`, `NamespaceHalted`) is tried again in the next nightly run, because that day has only 23 hours. What is tried once a week comes in the eighth night.
- A wrong registry password is sent once in every run instead of less and less often.
- There are no health paths and no metrics.
- To update Watchtower-K8s itself, put the `image` line of the new release in the CronJob. A CronJob is not followed, so it never updates itself. Applying the whole manifest creates the Deployment again, which then updates apps at any hour; delete it again if you do.

## Uninstall

```sh
kubectl delete -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

This deletes the namespace `watchtower-k8s` with everything in it. Your apps keep running, on the image they run now. Their image fields are as you wrote them, so there is nothing to put back. The Roles of `rbac-pull-secrets.yaml` and of the namespaced install are in other namespaces; delete them with their own files.

One exception: an app with `IfNotPresent` that 0.1 or 0.2 updated, and that got no update since, still has a digest behind its tag and stays on that image. Do not just apply the plain tag again once the controller is gone: the node may still have an older image under it and would start that one. Apply it together with `imagePullPolicy: Always`, or leave the digest until you change the tag, and remove it then: Kubernetes ignores the tag when there is a digest.

To remove the annotations from all workloads in all namespaces, which restarts nothing:

```sh
kubectl annotate deployments,statefulsets,daemonsets --all -A \
  watchtower-k8s/state- watchtower-k8s/enable- watchtower-k8s/monitor-only- watchtower-k8s/containers- watchtower-k8s/cooldown-
```

The annotation `watchtower-k8s/restartedAt` on the pod templates does no harm, and neither does `watchtower-k8s/images` where 0.1 or 0.2 left it. Removing them would restart the pods, so leave them. The pull containers that a pod still lists are gone when the pod is replaced.
