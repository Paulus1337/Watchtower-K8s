The controller reads workloads and patches their templates through the Kubernetes API. Neither installation grants permission to create pods, run helper DaemonSets, inject ephemeral containers or read Secrets. Workload patch access is powerful. Read [what patch means](#what-patch-means).

## The standard install

The 0.4 `install.yaml` gives the controller these rights through two ClusterRoles.

- **Deployments, StatefulSets, DaemonSets: `get`, `list`, `watch`, `patch`.** It finds your apps, follows their rollout status, writes its state on them and restarts them.
- **ReplicaSets: `get` only.** For a Deployment the controller reads a pod's ReplicaSet by name in the same namespace. It checks both controller owner UIDs before using the pod. The role permits a full read of any named ReplicaSet in scope. It grants no ReplicaSet list, watch or write.
- **Pods: `list`, `watch`.** It sees which images your apps run on each node and follows pod changes during updates.
- **Events: `create`.** It tells you what it did, next to the app.
- **Nodes: `list`.** It knows the platforms of your nodes.

The standard manifest also includes an [admission policy](#the-admission-policy). The API server applies it to new pods. The controller gets no permission to change it.

The [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces) gives the same rights without the one on nodes, in the namespaces you choose, and has no admission policy. The tables below have the details, and what stops when a right is taken away.

## The minimum

These three rules cover the default workload kinds. They allow the controller to read each app and its pods, verify ownership and patch the app.

```yaml
rules:
  - apiGroups: [apps]
    resources: [deployments, statefulsets, daemonsets]
    verbs: [get, list, patch]
  - apiGroups: [apps]
    resources: [replicasets]
    verbs: [get]
  - apiGroups: [""]
    resources: [pods]
    verbs: [list]
```

| Right | Why it is needed |
| --- | --- |
| Deployments, StatefulSets, DaemonSets: `get`, `list` | Find the apps, and read each one again when it is its turn. Keep all three kinds, also when you do not use one of them: without one, the whole namespace is skipped. |
| Deployments, StatefulSets, DaemonSets: `patch` | Write state on the workload. Update its pod template to an approved digest and record the rollout. Rollback restores a prior digest. Later updates replace only pins managed by Watchtower. |
| ReplicaSets: `get` | Verify that the pod belongs to this ReplicaSet and the ReplicaSet belongs to this Deployment. If the read fails, the controller cannot verify the pod. |
| Pods: `list` | Read pod placement, ownership, readiness, runtime image IDs and the names of pull secrets. |

For these permissions only, use the [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces) and keep the three rules above in the application Role. Set the supported platforms. Without watches or Event creation, the controller polls and reports through logs and any configured notifications.

Without workload list access, Watchtower cannot monitor or change workloads. See [what the error means and how to restore access](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#when-watchtower-cannot-read-workloads).

### When access changes

Watchtower rechecks access during normal scans and when an operation comes due. After you fix a Role or binding, leave the controller running. The next eligible operation checks the current state again. Polling covers interrupted watches while they reconnect. Events that failed to publish are not replayed. A completed `--run-once` process needs another run.

If Kubernetes denies the automatic Node list, Watchtower discards previously discovered platforms. It checks registry tags, reports incomplete coverage and holds updates, including group changes, CronJob template writes and one-time requests. Restoring access lets the next full scan discover platforms and resume normal decisions. Existing cooldown, window, ownership and admission checks still apply. A permission change by itself does not trigger a scan.

### Patch permissions

During a normal pass, Watchtower asks Kubernetes once per namespace and workload kind whether its ServiceAccount may patch that kind. The SelfSubjectAccessReview omits the object name. A denial or unavailable review puts affected apps in [degraded monitoring](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#read-the-scan-summary). Dry runs skip this review.

For private images, read-only monitoring can still use the configured registry credentials. If you enable `--pull-secrets`, only pods with verified owners can supply pull credentials. A registry digest alone cannot establish what is running. Look for `status=unverified` in the image log.

If a Role restricts `patch` to `resourceNames`, compare the broad grant with a named grant. Replace `shop` and `web` with the actual namespace and Deployment. These commands require permission to impersonate the ServiceAccount.

```sh
kubectl auth can-i patch deployments.apps -n shop --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
kubectl auth can-i patch deployments.apps/web -n shop --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
```

If only the second check returns `yes`, `--try-patch` skips the broad review and lets Kubernetes decide each named request. It defaults to `false`. A 403 still blocks the patch. Check the Role, the RoleBinding subject and its namespace. Admission policies, selectors, dry runs and rollout safeguards still apply.

### ReplicaSet access

Prefer `get` on `replicasets.apps` so Watchtower can check both owner UIDs. By default an unverifiable Deployment falls back to monitoring. If an operator accepts weaker ownership evidence, `--assume-replicasets` permits a limited fallback specifically when Kubernetes returns 403 on a ReplicaSet read. The default is `false`.

The Deployment must have a nonempty selector and no group membership or pending group operation. Both `IfNotPresent` and `Always` work for app and init containers. A missing or mismatched owner reference still blocks the update. A 404 or a mismatched ReplicaSet UID cannot trigger the fallback.

Look for `ownership assumed` and `mode="Deployment patch only"`. Watchtower can patch the Deployment under the usual authorization and admission checks. In this mode Watchtower never reads pod pull secrets. Use controller registry credentials if the tag is private. Restore the ReplicaSet read to regain full verification.

### What `patch` means

Kubernetes cannot limit it to a few annotations. Whoever may patch a workload can stop it, or let it run any image with every Secret and ServiceAccount of its namespace. Such a pod can also get root rights on its node, unless the namespace has a [Pod Security level](https://kubernetes.io/docs/concepts/security/pod-security-standards/) (`baseline` or `restricted`) that forbids it.

So whoever takes over this controller controls every namespace it has these rights for. With `install.yaml` that is the whole cluster, also `kube-system`: `--exclude-namespaces` is a setting, not a limit on the right. Therefore:

- Give only cluster admins access to the namespace `watchtower-k8s`.
- Use the namespaced install when you need the controller in a few namespaces only.
- Keep the fixed version of the release manifest, unless you accept the same for whoever publishes its image: with a moving tag the controller [updates itself](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself), and whoever can push that tag gets these rights.

## What the manifests add

Each of these rights is for one thing, and the last column says what stops without it. Applying `install.yaml` again, as for an update, brings back a right that you took away:

| Right | What you get for it | Without it |
| --- | --- | --- |
| Workloads: `watch` | Request labels and rollout changes wake it. | It falls back to scheduled checks. |
| Pods: `watch` | Pod status changes wake active rollout checks. | A 403 logs `pod watch forbidden`. Workload watches continue and active rollouts are polled every 60 seconds. |
| Events: `create` | The messages show up in `kubectl get events`, next to the app. | They are still in the log and go to your webhook. The log says `event not sent`. |
| Nodes: `list` (own ClusterRole `watchtower-k8s-nodes`) | Discover node platforms and check Node health before optional StatefulSet eviction. | With automatic discovery, a denial switches to monitoring only. To update without Node discovery, set every supported platform explicitly, for example `--platforms=linux/amd64`. Eviction still requires Node access. |
| Secrets: `get`, by name (`rbac-pull-secrets.yaml`, not installed by default) | It checks private images with your pull secrets, only with `--pull-secrets`. | Private images are not checked, unless you set up [another way](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries). |

Both manifests grant ReplicaSet reads by name, workload and pod watches and Event creation. The standard install grants them cluster-wide. The namespaced install grants them in each selected namespace. Only the standard install grants node listing. Neither grants Secret reads or eviction rights by default.

When upgrading from a build with helper permissions, remove the old `watchtower-k8s-pull` Role, RoleBinding and NetworkPolicy from the controller namespace. Applying the new manifests alone leaves these objects in place. Remove any separate `pods/ephemeralcontainers` patch grants and pod or DaemonSet creation grants for this controller.

For example, without the right to list nodes:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_PLATFORMS=linux/amd64
kubectl delete clusterrolebinding,clusterrole watchtower-k8s-nodes
```

**Read-only scans.** Set `--dry-run` and remove `patch` from the first rule in the minimum example. Check the log to see what the controller would update.

### The admission policy

The cluster-wide manifest retains a [MutatingAdmissionPolicy](https://kubernetes.io/docs/reference/access-authn-authz/mutating-admission-policy/) and binding for older templates on Kubernetes 1.36 and newer. For a matching `IfNotPresent` image the API server can append the digest from the `watchtower-k8s/approved` annotation to the new pod. The development controller writes the digest directly in the workload image field. These new pins need no admission policy.

- It only looks at new pods with this annotation, and in those only at the containers with `IfNotPresent` whose image is the one of the annotation. Nothing else in the cluster is touched.
- When it cannot do its work, the pod starts as it would without it (`failurePolicy: Ignore`).
- The controller checks a proposed change by sending a dry-run patch to the actual workload. This does not prove that a later pod will pass admission or that a node can pull the image. No test pod is created.
- The manifest uses the stable `admissionregistration.k8s.io/v1` API for these two resources. On Kubernetes
  before 1.36, omit both objects to avoid `no matches for kind` errors.
- It is cluster-wide, so it is not in the namespaced install. An admin of the cluster can add it, once for all namespaces:

Use the file for your installed version. For example, after downloading the cluster-wide 0.4 release manifest,
apply just the two policy objects.

```sh
kubectl apply -l app.kubernetes.io/component=policy -f install.yaml
```

## Optional CronJob access

Both installations leave CronJobs off. To manage future scheduled runs, use `rbac-cronjobs.yaml` from the matching release. Set the Role and RoleBinding namespaces to the application namespace and check the ServiceAccount name and namespace. Apply one copy per selected namespace, set `WATCHTOWER_NAMESPACES` to those namespaces and enable `WATCHTOWER_CRONJOBS=true`. The namespace setting applies to all workload kinds. A namespaced Role cannot authorize a cluster-wide list.

The Role grants `get`, `list` and `patch` on CronJobs and only `list` on Jobs. Listing exposes full Job specifications in that namespace. Treat CronJob patch access like [other workload patch access](#what-patch-means). The controller can read Job results and change the template for future runs. It cannot create, patch or delete Jobs through this Role.

## Optional StatefulSet recovery

The [recovery example](https://github.com/Paulus1337/Watchtower-K8s/blob/main/deploy/rbac-statefulset-recovery.yaml) is separate from both installations. It allows a fresh read of the named pod and an eviction request for that name only, plus a list of disruption budgets in the same namespace. The controller also checks the node with its existing read access. Never bind this Role across namespaces. Review the [requirements and disruption risk](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery) first.

## What it never gets

- **Your Secrets.** It has no right to read or list them, except the pull secrets that you name yourself. Kubernetes does give it the whole manifest of an app, so a password that somebody wrote straight into an environment variable is in there. The controller does not use, log or send it, but such a password belongs in a Secret.
- **Direct creation or deletion of workloads.** Neither installation grants permission to create or delete pods, DaemonSets, Deployments, StatefulSets or Jobs in any namespace. Kubernetes replaces pods when their workload changes. The optional recovery Role adds a named eviction request that can cause Kubernetes to remove a pod.
- **Commands, logs or connections.** Neither manifest grants `exec`, logs, port forwarding or ephemeral container access. The controller accepts no incoming connections. Its NetworkPolicy denies ingress when enforced.
- **Anything else in the cluster.** No ConfigMaps, Services, volumes, Namespaces, ServiceAccounts, Roles or Leases.
- **The machines behind your nodes.** Its own pod has no Docker or containerd socket, no host path and no host network. The nodes pull images themselves, as always. The controller runs as a normal user, without capabilities, in a read-only container.
- **An open port.** Nothing connects to it, it only makes connections itself: [what it talks to](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy).

The standard manifests allow outbound [Kubernetes watches](https://kubernetes.io/docs/reference/using-api/api-concepts/#efficient-detection-of-changes) on Deployments, StatefulSets, DaemonSets and pods. No port opens. The controller never watches Secrets. During an update it follows one workload by name and one set of pods by namespace and selector at a time.

After a successful scan the controller watches workload metadata for `update-now` and `check-now`. It uses up to six request watches and rotates through larger namespace lists. Missing or broken watches, deferred requests and failed reads can trigger a filtered list after 30 seconds. Dry runs and one-shot runs skip the request watches and fallback lists.

## Check it yourself

Start with [`--doctor`](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#check-controller-access). It uses the controller identity and reviews the configured scope. A watch warning means the controller may need to poll. Test the specific RoleBinding in the affected namespace.

This shows everything it may do in the namespace `default`. After the namespaced install, name one of the namespaces you chose there:

```sh
kubectl auth can-i --list -n default --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
```

For a 0.4 Deployment, check the service account in each watched namespace. Replace `default` as needed.
The expected answers with just the supplied roles are `yes`, `no` and `no`. These checks require permission
to impersonate the service account.

```sh
kubectl auth can-i get replicasets.apps -n default --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
kubectl auth can-i list replicasets.apps -n default --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
kubectl auth can-i watch replicasets.apps -n default --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
```

Check the rights for the API calls that failed. In clusters with default ServiceAccount permissions, the list may also include access to `selfsubject` reviews and public certificates.

```sh
kubectl auth can-i watch pods -n default --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
kubectl auth can-i list nodes --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
kubectl auth can-i create selfsubjectaccessreviews.authorization.k8s.io --as=system:serviceaccount:watchtower-k8s:watchtower-k8s
```

### Does your cluster enforce these rights?

RBAC rules only control access when the API server uses the RBAC authorizer. Other enabled authorizers can
also grant access. Check a ServiceAccount that should have no access to Secrets.

```sh
kubectl auth can-i list secrets --as=system:serviceaccount:default:default -A
```

A `no` rules out this particular cluster-wide list request. A `yes` warrants checking the account's role bindings
and the cluster's authorization configuration. Neither answer alone tells you whether RBAC is enabled.
On a self-managed API server, review its authorization configuration file or the `--authorization-mode` flag.
