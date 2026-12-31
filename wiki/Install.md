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

The 0.4 manifest includes two policy objects that need Kubernetes 1.36 or newer. On older clusters, omit
`MutatingAdmissionPolicy` and `MutatingAdmissionPolicyBinding` from your copy before applying it. Otherwise
`kubectl apply` can report `no matches for kind` and exit with code 1. Check for any other errors as well.

**From Docker Hub instead**: every release also has `install-dockerhub.yaml`, the same file with the image `docker.io/paulus1337/watchtower-k8s` at the same version and digest. The signature, the provenance and the SBOM of the image are on ghcr.io only.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install-dockerhub.yaml
```

**Take the manifest of a release**, as these commands do: it names the image by its digest, so the controller never changes by itself. The files below `deploy/` in the repository name the tag alone, and a controller that is started from them follows its own tag like that of any other app.

**What you need**

- Version 0.4 requires Kubernetes 1.32 or newer and a Linux node with an amd64 or arm64 CPU.
  Pulls through image volumes need 1.35 or newer. The admission policy needs 1.36 or newer.
- For Deployments, version 0.4 needs `get` on `replicasets.apps` in each watched namespace. Both 0.4
  manifests include it. If you already run an older image, [update the permissions first](#update-watchtower-k8s-itself).
- A way from that node to your registries, directly or [through a proxy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy).
- For `IfNotPresent`, use the admission policy on Kubernetes 1.36 or newer. Without a working policy the fallback
  needs containerd and permission to patch ephemeral containers. Check your runtime with `kubectl get nodes -o wide`.
- Bash for the commands in this wiki. On Windows, use WSL or Git Bash.
- OpenShift is not tested: by default it refuses the fixed user of the manifest.

### Try a prerelease

A version such as `0.4.0-dev.1` is a prerelease. The stable install above follows `latest`. Check the release
list for a published prerelease before running this example, and substitute the published version.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/download/v0.4.0-dev.1/install.yaml
```

The [list of releases](https://github.com/Paulus1337/Watchtower-K8s/releases) shows the newest one. Every prerelease has the same files as a release, also those for Docker Hub, and its image is signed in the same way.

The image tag `dev` names the newest prerelease, or the newest release when that is newer. To follow it, [let the controller update itself](#update-watchtower-k8s-itself) with `dev` in place of `latest`.

To return to a release, apply its `install.yaml`. From 0.4 back to 0.3 takes [two more steps](#update-watchtower-k8s-itself).

## The first day

**Leave one app alone**, here the Deployment `web` in the namespace `default`:

```sh
kubectl annotate deployment web -n default watchtower-k8s/enable=false
```

Before installing, exclude any Deployment that needs a backup before updating. StatefulSets are monitored by default.
An explicit `watchtower-k8s/enable: "true"` or `--statefulsets` can enable updates for them. A tag such as `latest`
can move to a new major version. Going back to the old image does not bring old data back.

The annotation stops the controller, not Kubernetes: a pod that starts for another reason takes what the tag names then (`Always`), or what its node has under the tag (`IfNotPresent`). To hold an app on exactly one image, write the digest of that image behind its tag as well: see [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations).

**Report new images by default**

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_MONITOR_ONLY=true
```

It still writes its state annotation on the apps. An app with `watchtower-k8s/monitor-only: "false"` can update automatically. [Update now](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#update-now) can update a monitored app or group once. `WATCHTOWER_DRY_RUN=true` changes nothing in the cluster and only writes the log.

**Update StatefulSets too** (new in 0.4). Make a backup of each one first: every new image that was found more than a day ago is used from the next run on, one app at a time, and going back to the old image does not bring old data back. A tag such as `postgres:17` stays within one major version, `latest` does not. Then say yes for one of them:

```sh
kubectl annotate statefulset db -n default watchtower-k8s/enable=true
```

or for all of them, also for ones that are made later:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_STATEFULSETS=true
```

With that switch, `watchtower-k8s/enable=false` on a StatefulSet still leaves that one alone. The cooldown, update
window, monitor-only setting and rollout limit still apply. Automatic
[StatefulSet recovery](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery)
requires separate opt-ins and additional permissions.

**Try a zero cooldown in 0.4** on a different, enabled test Deployment named `demo` with no existing cooldown
override. Ask the controller to check just this app with `check-now=true`. No controller restart is needed.
The update still needs a free rollout slot and a settled workload. The update window and monitor-only settings apply.

```sh
kubectl annotate deployment demo -n default watchtower-k8s/cooldown=0
kubectl label deployment demo -n default watchtower-k8s/check-now=true --overwrite
```

If the pods already run the newest image, no rollout starts. The zero cooldown also applies to future updates.
After the demo, remove the override with
`kubectl annotate deployment demo -n default watchtower-k8s/cooldown-`.

## Update Watchtower-K8s itself

The manifest of a release names one version of the image with its digest, and the controller leaves an image with a digest alone. So a standard install never changes by itself.

**By hand.** For a cluster-wide install, apply the new release's `install.yaml`. Settings made with
`kubectl set env` survive that. For a [namespaced install](#only-a-few-namespaces) or a
[CronJob](#as-a-cronjob-for-example-only-at-night), change only the image if permissions have stayed the same.

**Coming from 0.3 or an earlier build of 0.4.** Changing the image alone leaves the old permissions in place.
Before switching images, grant `get` on `replicasets.apps` in each watched namespace. Without it the controller
cannot verify which pods belong to a Deployment and will not update it. No ReplicaSet list, watch or write is needed.

- Cluster-wide install. Apply the new `install.yaml`. On Kubernetes 1.32 through 1.35, omit both admission
  policy objects as in the [quick start](#quick-start). Keep the ReplicaSet rule on every supported version.
- Namespaced install. Merge the changes from `install-namespaced.yaml` into your copy. Apply the updated
  `watchtower-k8s` Role in every watched namespace before updating the controller. Keep your namespaces and platforms.
- CronJob. Apply the matching permissions without the controller Deployment, then update the CronJob image.
- Custom roles. Compare them with [the minimum](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-minimum)
  and [check access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#check-it-yourself).

Both 0.4 manifests also grant `watch` on Deployments, StatefulSets, DaemonSets and pods. Without watches,
request labels and rollout progress rely on scheduled checks. The `watchtower-k8s-pull` Role, RoleBinding and
NetworkPolicy belong in the controller namespace. On Kubernetes 1.36+ a cluster admin can add the admission
policy and binding separately for a namespaced install. For pull fallbacks, check the log for `no pull on every node`
and `no exact versions`. Automatic rollback defaults to on for eligible Deployments and DaemonSets.
`WATCHTOWER_ROLLBACK=false` changes the default. Check app and group overrides too.

**Back from 0.4 to 0.3.** Version 0.3 does not know the annotation `watchtower-k8s/approved`. It reports `InvalidConfig` for every app that has it and leaves the app alone. So delete the admission policy, and then take the annotation out of the pod template of each such app, which restarts it:

```sh
kubectl delete mutatingadmissionpolicybinding,mutatingadmissionpolicy watchtower-k8s
kubectl patch deployment web -n default -p '{"spec":{"template":{"metadata":{"annotations":{"watchtower-k8s/approved":null}}}}}'
```

**Coming from 0.1 or 0.2.** Those versions wrote a digest behind the tag of an app with `IfNotPresent`, such as `nginx:1.27@sha256:...`. From 0.3 on the controller writes none in an update:

- A digest of an older version stays until the next update of that container, which puts the plain tag back. Nothing is restarted only for that.
- When you apply your own manifest before that, the digest is gone at once, and the pods start what their nodes have under the tag. If that is not the image of the last update, the controller has the nodes pull the tag and restarts the app once.
- Without a working admission policy, `IfNotPresent` needs the fallback pull. Disabling it with
  `--pull-first=false` or removing the right on ephemeral containers leaves those apps at `PullNeeded`.
- [Going back](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#going-back-to-the-old-version)
  works with the command in the message. With `IfNotPresent`, `kubectl rollout undo` can also restore a digest
  recorded in the old pod template if the admission policy still applies it.
- Those versions never moved the tag of a node. A node that ran the app before them can still have the image from that time under the tag, and a pod that lands there after the first update starts it. It is [repaired](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#several-nodes-and-ifnotpresent); for an app that is spread over many nodes, `imagePullPolicy: Always` avoids it.
- Where the nodes cannot be made to pull (`PullNeeded`), an app keeps the digest of the older version. Give it `imagePullPolicy: Always`, and the next update takes the digest out. When that image is gone from the registry and no pod can start, the controller restarts the app with the plain tag by itself.
- An app that you took back with the command of a message of version 0.2 keeps that digest now (`DigestPinned`): take it out to have the app updated again. The same holds when your manifest took a digest of those versions out and `kubectl rollout undo` brings it back while its image is the one that runs.

**By itself.** Write a moving tag into the Deployment of the controller, and it follows its own image like any other app: it finds a new release, waits for the cooldown and restarts itself with the new image. `latest` is always the newest release; the tag of a minor version, such as `0.3`, moves with its patch releases only; `dev` also moves with every [prerelease](#try-a-prerelease). `imagePullPolicy: Always` is advised with it: with `IfNotPresent` another node can still have an older controller under the tag. This sets both:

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
- A release that you install by hand can be [verified first](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#verify-a-release-before-you-install-it). An image that comes by itself is only verified when [a policy of your cluster](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) does that.
- Only the image changes. Apply new permissions before following a moving tag. Version 0.4 needs ReplicaSet reads even for its own Deployment.
- An image that does not start leaves nobody to report it: the old controller is stopped before the new one starts, and no app is updated until you notice.

**Switch it off, or go back** after a version that does not work: apply the `install.yaml` of a [release](https://github.com/Paulus1337/Watchtower-K8s/releases), or after the namespaced install use the `kubectl set image` command of its release notes. Both put a version with its digest back, and the controller leaves that alone.

## Rights

It may read your apps, their pods and individual ReplicaSets, patch your apps, have running pods pull an image, and write Events: with `install.yaml` in all namespaces, and it may list your nodes then, with the [namespaced install](#only-a-few-namespaces) only in the namespaces you choose. In its own namespace it may also create and delete the DaemonSets that pull images. The page [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) has every right with its reason, what it never gets, how to give it less, and how to check it.

## CPU and memory

The manifests reserve no CPU and no memory and set no limit (new in 0.4), for the controller and for the pods that only pull an image. Such values are the choice of the owner of the cluster, and Kubernetes has a place for them: a [LimitRange](https://kubernetes.io/docs/concepts/policy/limit-range/) in the namespace `watchtower-k8s` gives its values to every pod there that names none.

- For the controller alone, set them after you applied the manifest, and always both in one command, because a limit alone becomes the reservation too:

```sh
kubectl set resources deployment/watchtower-k8s -n watchtower-k8s --requests=cpu=10m,memory=16Mi --limits=cpu=200m,memory=128Mi
```

- A namespace with a ResourceQuota for CPU or memory refuses pods that name none. Such a namespace needs the LimitRange.
- The price: when a node runs short of memory, pods without a reservation are among the first that Kubernetes removes from it. The controller starts again when there is room, and looks at everything again.
- An install of 0.3 keeps its values (10m and 16Mi reserved, limits 200m and 128Mi) until you apply the manifest of 0.4.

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
2. Download the file from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases) and replace the example values: the namespace `apps` in the last Role, in the last RoleBinding and in `--namespaces`, and `--platforms`, which has to be set here (`kubectl get nodes -L kubernetes.io/os,kubernetes.io/arch` shows yours). The Role and the RoleBinding `watchtower-k8s-pull` stay in the namespace `watchtower-k8s`. `install-namespaced-dockerhub.yaml` is the same file with the image from Docker Hub.
3. For more namespaces, repeat the Role and the RoleBinding of `apps` for each and list all of them in `--namespaces`.
4. `kubectl apply -f install-namespaced.yaml`
5. On Kubernetes 1.36 and newer, an admin of the cluster can add [the admission policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy), once for all namespaces.

For a later release with the same permissions, use the image command in the release notes. Alternatively, download
its `install-namespaced.yaml` and take the pinned image from that file.

```sh
IMAGE="$(sed -n 's/^ *image: //p' install-namespaced.yaml)"
if [[ "$IMAGE" =~ @sha256:[a-f0-9]{64}$ ]]
then
  kubectl set image -n watchtower-k8s deployment/watchtower-k8s "watchtower-k8s=$IMAGE"
fi
```

Use `install-namespaced-dockerhub.yaml` in the command for Docker Hub. The digest keeps the controller on that
release. Applying an unedited namespaced file would restore its example values. Applying `install.yaml` grants
cluster-wide permissions.

## As a CronJob, for example only at night

For most wishes about the time, [an update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) is easier (new in 0.4) and needs none of this: `kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_WINDOW=22:00-06:00 TZ=Europe/Amsterdam` for all apps, or the annotation for one app.

With `--run-once` the program does one run, finishes the updates of that run and stops. In a CronJob you choose the time.

1. Install one of the variants above and delete its Deployment: `kubectl delete deployment watchtower-k8s -n watchtower-k8s`.
2. Take the `image` line from the release manifest, where it is pinned by digest.
3. The settings of the deleted Deployment do not come along: add yours to `args`. After the namespaced install these are at least its `--namespaces` and `--platforms`, without them every run ends with exit code 1.
4. Apply this.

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
- A single run has no health responder. Configured OTLP signals are sent without retries.
- To update Watchtower-K8s itself, [update its permissions](#update-watchtower-k8s-itself) first and put the new release's `image` line in the CronJob. Omit the Deployment so you do not start a second controller. The CronJob never updates itself.

## Uninstall

Check the installed version, rollback pins and namespace contents first. The following example applies only to a
cluster-wide install from the current stable release.

```sh
kubectl delete -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

Use the same manifest you installed, including the version and your local edits. When removing a prerelease,
`latest` can miss objects. If you omitted the policy and binding on an older cluster, leave them out here too.

Deleting the cluster-wide installation deletes the namespace `watchtower-k8s` and everything in it. The 0.4
manifest also removes the admission policy and binding. Before uninstalling, check image fields and
`watchtower-k8s/approved` for rollback pins. Store any required digest in the image field of your own manifest
first. Without the policy, a new pod with `IfNotPresent` can start a different image from the node's cache.

For a namespaced install, delete your customized `install-namespaced.yaml` instead. It leaves the controller namespace
in place. Remove separately installed pull secret and recovery permissions with your own copies of their manifests.
Keep any disruption budget your apps still need.

An app that still has a digest from 0.1 or 0.2 keeps that version. With `IfNotPresent`, switching to a plain tag
can start an older cached image. Keep the digest until you change the tag or switch to `Always` when removing it.

After uninstalling, remove saved state, settings and pending request labels only if you want to discard them.
These commands affect all namespaces. They leave pod templates untouched, including any settings stored there.

```sh
kubectl annotate deployments,statefulsets,daemonsets --all -A \
  watchtower-k8s/state- watchtower-k8s/enable- watchtower-k8s/monitor-only- watchtower-k8s/containers- \
  watchtower-k8s/cooldown- watchtower-k8s/window- watchtower-k8s/group- watchtower-k8s/group-witness- \
  watchtower-k8s/rollback- watchtower-k8s/group-rollback- watchtower-k8s/statefulset-recovery-
kubectl label deployments,statefulsets,daemonsets --all -A watchtower-k8s/update-now- watchtower-k8s/check-now-
```

Removing `watchtower-k8s/restartedAt`, `watchtower-k8s/approved` or a legacy `watchtower-k8s/images` annotation
from a pod template causes a rollout. If an admission policy is still active, it can still apply an approved
digest on new pods. Pull containers disappear when their pod is replaced.
