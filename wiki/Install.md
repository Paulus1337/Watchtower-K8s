## Quick start

Read [which rights it gets](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) first, or take the [namespaced install](#only-a-few-namespaces). The command below installs the latest stable release. This wiki also describes changes in development for 0.4. Earlier prereleases can use different permissions and update methods.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install.yaml
```

That is all: no flag, no annotation and no second step. It creates the namespace `watchtower-k8s` with one small pod in it, and from then on your Deployments and DaemonSets are kept on the newest image of their tag, with `imagePullPolicy: IfNotPresent` and with `Always`. The first run starts at once, the first update comes after 24 hours at the earliest. See what it found:

```sh
kubectl logs -n watchtower-k8s deployment/watchtower-k8s
kubectl get events -A --field-selector reason=UpdateAvailable
```

The cluster-wide 0.4 manifest includes a compatibility policy and binding for templates that still rely on `watchtower-k8s/approved`. New image pins work without them. On Kubernetes before 1.36, omit `MutatingAdmissionPolicy` and `MutatingAdmissionPolicyBinding` from your copy before applying it. Otherwise `kubectl apply` can report `no matches for kind` and exit with code 1. Check for any other errors as well.

**From Docker Hub instead**: every release also has `install-dockerhub.yaml`, the same file with the image `docker.io/paulus1337/watchtower-k8s` at the same version and digest. The signature, the provenance and the SBOM of the image are on ghcr.io only.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/latest/download/install-dockerhub.yaml
```

**Take the manifest of a release**, as these commands do: it names the image by its digest, so the controller never changes by itself. The files below `deploy/` in the repository name the tag alone, and a controller that is started from them follows its own tag like that of any other app.

**What you need**

- Version 0.4 requires Kubernetes 1.32 or newer and a Linux node with an amd64 or arm64 CPU.
- Both 0.4 manifests grant `get` on `replicasets.apps` to verify Deployment ownership. Without that permission, Deployments default to [monitoring](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#replicaset-access). If you already run an older image, [update the permissions first](#update-watchtower-k8s-itself).
- A way from that node to your registries, directly or [through a proxy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Questions-and-limits#my-cluster-reaches-the-internet-only-through-a-proxy).
- The nodes that start workload pods must be able to pull the selected digests. For private images, check both the workload and [controller credentials](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries).
- Bash for the commands in this wiki. On Windows, use WSL or Git Bash.
- OpenShift is not tested: by default it refuses the fixed user of the manifest.

### Try a prerelease

A version such as `0.4.0-dev.2` is a prerelease. The stable install above follows `latest`. Check the release
list for a published prerelease before running this example, and substitute the published version.

```sh
kubectl apply -f https://github.com/Paulus1337/Watchtower-K8s/releases/download/v0.4.0-dev.2/install.yaml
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

Disabling updates preserves existing pins. For an unpinned tag, `Always` can pick up a newer image on restart and `IfNotPresent` can reuse a cached image. Pin a specific image in your own manifest to hold it. See [Settings](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#annotations).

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

The release manifest supplies a user pin for the controller image. It stays at that version until you change it.

**By hand.** For a cluster-wide install, apply the new release's `install.yaml`. Settings made with
`kubectl set env` survive that. For a [namespaced install](#only-a-few-namespaces) or a
[CronJob](#as-a-cronjob-for-example-only-at-night), change only the image if permissions have stayed the same.

**Coming from 0.3 or an earlier build of 0.4.** Changing the image alone leaves the old permissions in place.
Before switching images, grant `get` on `replicasets.apps` in each watched namespace for verified Deployment updates. Without it Deployments default to [monitoring only](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#replicaset-access). No ReplicaSet list, watch or write is needed.

- Cluster-wide install. Apply the new `install.yaml`. On Kubernetes 1.32 through 1.35, omit both admission
  policy objects as in the [quick start](#quick-start). Keep the ReplicaSet rule on every supported version.
- Namespaced install. Merge the changes from `install-namespaced.yaml` into your copy. Apply the updated
  `watchtower-k8s` Role in every watched namespace before updating the controller. Keep your namespaces and platforms.
- CronJob. Apply the matching permissions without the controller Deployment, then update the CronJob image.
- Custom roles. Compare them with [the minimum](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-minimum)
  and [check access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#check-it-yourself).

Both manifests grant `watch` on Deployments, StatefulSets, DaemonSets and pods. Without watches, request labels and rollout progress rely on scheduled checks. Remove the old `watchtower-k8s-pull` Role, RoleBinding and NetworkPolicy from the controller namespace. Remove obsolete ephemeral container patch permissions from custom roles as well. Applying the new manifests leaves unrelated objects and grants in place.

Before moving to a build that pins images directly, remove obsolete settings for advance image pulls from the controller arguments and environment. Review [GitOps reconciliation](https://github.com/Paulus1337/Watchtower-K8s/wiki/Helm-and-GitOps) because updated image fields will contain digests.

Automatic rollback defaults to on for eligible Deployments and DaemonSets.
`WATCHTOWER_ROLLBACK=false` changes the default. Check app and group overrides too.

**Back from 0.4 to 0.3.** Preserve any required pin in your own manifest before downgrading. Version 0.3 does not recognize `watchtower-k8s/approved`. For installations using the compatibility policy, first migrate all affected workloads to explicit digests. Remove the policy and binding only after checking that no other apps need them. Removing the annotation from a pod template causes a rollout. This example uses the Deployment `web`.

```sh
kubectl delete mutatingadmissionpolicybinding,mutatingadmissionpolicy watchtower-k8s
kubectl patch deployment web -n default -p '{"spec":{"template":{"metadata":{"annotations":{"watchtower-k8s/approved":null}}}}}'
```

**Coming from 0.1 or 0.2.** Older versions could write `tag@digest` and a `watchtower-k8s/images` annotation. Inspect live images and saved state before changing either. Keep a required digest in the manifest. Removing a digest can start a different image on the next rollout.

**Automatic self-updates.** A watched controller Deployment can follow a moving tag. After the cooldown, Watchtower pins the approved digest and Kubernetes replaces the controller. The tag `latest` follows releases, a minor tag such as `0.3` follows patch releases, and `dev` follows [prereleases](#try-a-prerelease). Use `Always` for the first unpinned start so a cached tag cannot select a stale image. After pinning, either pull policy uses the specified digest.

```sh
kubectl patch deployment watchtower-k8s -n watchtower-k8s -p '{"spec":{"template":{"spec":{"containers":[{"name":"watchtower-k8s","image":"ghcr.io/paulus1337/watchtower-k8s:latest","imagePullPolicy":"Always"}]}}}}'
```

After the install from Docker Hub, write `docker.io` in place of `ghcr.io`. Then check these:

- A Deployment of 0.2 or older has the annotation `watchtower-k8s/enable: "false"`, and keeps it when only its image was changed. Remove it: `kubectl annotate deployment watchtower-k8s -n watchtower-k8s watchtower-k8s/enable-`
- The namespaced install follows itself only when its own namespace, `watchtower-k8s`, is in `--namespaces` and has the Role and the RoleBinding too.
- With `--all=false` its Deployment needs `watchtower-k8s/enable: "true"`, like every other app.
- The [CronJob example](#as-a-cronjob-for-example-only-at-night) opts the controller out of automatic updates.

An update of the controller shows like that of any app: the Events `UpdateAvailable`, `Updating` and `Updated` are on its Deployment, and the first line of its log names the version that runs.

The price:

- Whoever can push that tag gets the rights of the controller. With `install.yaml` that is the right to patch every workload of the cluster: see [what `patch` means](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#what-patch-means).
- A release that you install by hand can be [verified first](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#verify-a-release-before-you-install-it). An image that comes by itself is only verified when [a policy of your cluster](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#signatures-of-your-images) does that.
- Only the image changes. Apply new permissions before following a moving tag. Version 0.4 needs ReplicaSet reads even for its own Deployment.
- An image that does not start leaves nobody to report it: the old controller is stopped before the new one starts, and no app is updated until you notice.

**Stop self-updates or restore a release.** Disable updates on the controller Deployment first. A digest that Watchtower recorded for a moving tag can still be tracked.

```sh
kubectl annotate deployment watchtower-k8s -n watchtower-k8s watchtower-k8s/enable=false --overwrite
```

Keep the annotation in your own manifest. To restore a [verified release](https://github.com/Paulus1337/Watchtower-K8s/releases), set the controller image to its full tagged digest and check `kubectl rollout status -n watchtower-k8s deployment/watchtower-k8s`.

### Optional recovery during a pinned upgrade

A controller that cannot start cannot roll itself back. For one image-only upgrade, run this POSIX shell
block outside the cluster and keep it running. Use the standard single-container `Recreate` Deployment
with its default ten-minute progress deadline. Your account needs to read, list, watch and patch that
Deployment. The controller needs no extra permissions.

Check the context first. Pause GitOps for this Deployment. Apply any required permission changes.
If the controller followed a moving tag, disable self-updates as shown above. Then
[verify both releases](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#verify-a-release-before-you-install-it).
Replace the three placeholders with the context and the exact `image:` values from the working and new
release manifests, including the tags and full digests. Keep the working image available in the registry.
Use compatible releases with the same configuration. The procedure only restores the image. Run [`--doctor`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#check-controller-access) before the upgrade if available and again after startup. A successful rollout proves that the controller became Ready. Review its access report and scan summary for degraded coverage.

```sh
(
set +x
set -eu
context='YOUR_CONTEXT'
good='WORKING_IMAGE'
target='NEW_IMAGE'
name=watchtower-k8s
app=deployment/$name
stop() { echo "Stopped. Inspect $app before retrying." >&2; exit 1; }
k() { kubectl --context="$context" -n "$name" "$@"; }
[ -n "$context" ] && [ "$context" != YOUR_CONTEXT ] || stop
for image in "$good" "$target"; do
  case "$image" in
    *[!a-zA-Z0-9_./:@-]*) stop ;;
    ghcr.io/paulus1337/watchtower-k8s:?*@sha256:*|docker.io/paulus1337/watchtower-k8s:?*@sha256:*) ;;
    *) stop ;;
  esac
  hex=${image#*@sha256:}
  case "$hex" in *[!0-9a-f]*) stop ;; esac
  [ "${#hex}" = 64 ] || stop
done
[ "${good##*@}" != "${target##*@}" ] || stop
fields='{.metadata.uid}|{.metadata.resourceVersion}|{.metadata.generation}|{.status.observedGeneration}|'
fields=$fields'{.metadata.deletionTimestamp}|{.spec.paused}|{.spec.replicas}|{.spec.strategy.type}|'
fields=$fields'{.spec.template.spec.containers[*].name}|{.spec.template.spec.containers[0].image}|'
fields=$fields'{.status.updatedReplicas}|{.status.readyReplicas}|{.status.availableReplicas}|'
fields=$fields'{.status.conditions[?(@.type=="Progressing")].status}:'
fields=$fields'{.status.conditions[?(@.type=="Progressing")].reason}|{.spec}'
snapshot() {
  row=$(k get "$app" -o "jsonpath=$fields") || stop
  IFS='|' read -r uid rv gen seen deleting paused count strategy names current updated ready up reason spec <<EOF
$row
EOF
  case "$uid$rv" in *[!a-zA-Z0-9_.-]*) stop ;; esac
  [ -n "$uid" ] && [ -n "$rv" ] && [ -n "$gen" ] && [ "$seen" = "$gen" ] || stop
  [ -z "$deleting" ] && [ "$paused" != true ] && [ "$count:$strategy:$names" = "1:Recreate:$name" ] || stop
  [ "$current" = "$1" ] && [ -n "$spec" ] || stop
}
replace_image() {
  path=/spec/template/spec/containers/0
  k patch "$app" --type=json -o 'jsonpath={.spec}' -p "[
    {\"op\":\"test\",\"path\":\"/metadata/uid\",\"value\":\"$uid\"},
    {\"op\":\"test\",\"path\":\"/metadata/resourceVersion\",\"value\":\"$rv\"},
    {\"op\":\"test\",\"path\":\"$path/name\",\"value\":\"$name\"},
    {\"op\":\"test\",\"path\":\"$path/image\",\"value\":\"$1\"},
    {\"op\":\"replace\",\"path\":\"$path/image\",\"value\":\"$2\"}]"
}
healthy() { [ "$updated:$ready:$up:$reason" = 1:1:1:True:NewReplicaSetAvailable ] || stop; }
snapshot "$good"
healthy
original=$uid
expected=$(replace_image "$good" "$target") || stop
result=ok
k rollout status "$app" --timeout=12m || result=failed
snapshot "$target"
[ "$uid" = "$original" ] && [ "$spec" = "$expected" ] || stop
if [ "$result" = ok ]; then healthy; exit 0; fi
[ "$reason" = False:ProgressDeadlineExceeded ] && [ "${ready:-0}:${up:-0}" = 0:0 ] || stop
restored=$(replace_image "$target" "$good") || stop
k rollout status "$app" --timeout=12m || stop
snapshot "$good"
[ "$uid" = "$original" ] && [ "$spec" = "$restored" ] || stop
healthy
echo "Upgrade failed. Restored $good" >&2
exit 2
)
```

Exit 0 confirms the upgrade. Exit 2 reports a failed upgrade with the previous image healthy again.
A timeout or connection error alone never triggers recovery. If interrupted or a check fails, inspect the
Deployment and its Events. Resolve any concurrent change before trying again. Reconcile GitOps with the
verified running digest before resuming it.

## Rights

The controller can read workloads, pods and individual ReplicaSets, patch workloads and create Events. The standard installation grants these rights cluster-wide and permits node listing. The [namespaced install](#only-a-few-namespaces) limits access to selected namespaces. Neither grants pod creation, ephemeral container patches or DaemonSet creation. See [Minimal access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access) for the full list and optional permissions.

## CPU and memory

The controller manifest sets no resource requests or limits. A [LimitRange](https://kubernetes.io/docs/concepts/policy/limit-range/) in the namespace `watchtower-k8s` can supply defaults.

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
2. Download `install-namespaced.yaml` from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases). Replace `apps` in the Role, RoleBinding and `--namespaces`. Supply every relevant platform in `--platforms`. Use `kubectl get nodes -L kubernetes.io/os,kubernetes.io/arch` to check them. The file `install-namespaced-dockerhub.yaml` uses the Docker Hub image.
3. For more namespaces, repeat the Role and the RoleBinding of `apps` for each and list all of them in `--namespaces`.
4. `kubectl apply -f install-namespaced.yaml`
5. If older workloads still use `watchtower-k8s/approved`, check the [compatibility policy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#the-admission-policy) before changing their image fields.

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

## Manage scheduled workloads

To update images in other CronJobs, add the [optional CronJob Role and RoleBinding](https://github.com/Paulus1337/Watchtower-K8s/wiki/Minimal-access#optional-cronjob-access) in each watched namespace and set `WATCHTOWER_NAMESPACES` accordingly. Set `WATCHTOWER_CRONJOBS=true` on your existing controller. Read [how the first pin, confirmation and rollback work](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs) before enabling it. This keeps the controller running as a Deployment.

## As a CronJob, for example only at night

For most wishes about the time, [an update window](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#an-update-window) is easier (new in 0.4) and needs none of this: `kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_WINDOW=22:00-06:00 TZ=Europe/Amsterdam` for all apps, or the annotation for one app.

With `--run-once` the program does one run and stops. In a CronJob you choose the time. If you also manage other CronJobs, a later scan can confirm their scheduled Job results. Keep the controller's own `watchtower-k8s/enable: "false"` annotation in place.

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
  annotations:
    watchtower-k8s/enable: "false"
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

- After discovery the controller gives new updates four rollout timeouts to start (two hours by default). When that window closes, queued updates that could not start count as partial coverage and the run exits with code 1. Updates already in progress get one more rollout timeout or ten minutes, whichever is longer. At the final deadline Watchtower stops starting Kubernetes requests and exits with code 1 for unfinished work. A request already in progress may finish first. The next scan reads the live state before it continues.
- A denied read or patch does not queue the same app for another attempt in this run. Other eligible apps are still checked. See [coverage and fallbacks](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#read-the-scan-summary).
- `NotSettled` and `CheckFailed` are reported the first time instead of after 3 runs.
- What waits a day after a failure (`Retry`, `NamespaceHalted`) is tried again in the next nightly run, because that day has only 23 hours. What is tried once a week comes in the eighth night.
- A wrong registry password is sent once in every run instead of less and less often.
- A single run has no health responder. Configured OTLP signals are sent without retries.
- To update Watchtower-K8s itself, [update its permissions](#update-watchtower-k8s-itself) first and put the new release's `image` line in the CronJob. Omit the Deployment so you do not start a second controller.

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
`watchtower-k8s/approved` for required pins. Store any required digest in the image field of your own manifest
first. Without the policy, a new pod with `IfNotPresent` can start a different image from the node's cache.

For a namespaced install, delete your customized `install-namespaced.yaml` instead. It leaves the controller namespace
in place. Remove separately installed pull secret, CronJob and recovery permissions with your own copies of their manifests.
Keep any disruption budget your apps still need.

CronJob templates keep their image digests after uninstall. Keep any required pins in your own manifests. Removing a digest lets future runs use the tag according to the pull policy.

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

Removing `watchtower-k8s/restartedAt`, `watchtower-k8s/approved` or the `watchtower-k8s/images` annotation
from a pod template causes a rollout. If an admission policy is still active, it can still apply an approved
digest on new pods.
