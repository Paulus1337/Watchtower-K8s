The standard installation can read and patch workloads and have nodes pull images. It grants no Secret reads,
`pods/exec` access or direct creation or deletion of pods and workloads outside the controller namespace. Patching
workloads and adding ephemeral containers are powerful permissions. Read [what patch means](#what-patch-means).

## The standard install

The 0.4 `install.yaml` gives the controller these rights through two ClusterRoles and one namespaced Role.

- **Deployments, StatefulSets, DaemonSets: `get`, `list`, `watch`, `patch`.** It finds your apps, follows their rollout status, writes its state on them and restarts them.
- **ReplicaSets: `get` only.** For a Deployment the controller reads a pod's ReplicaSet by name in the same namespace. It checks both controller owner UIDs before using the pod. The role permits a full read of any named ReplicaSet in scope. It grants no ReplicaSet list, watch or write.
- **Pods: `list`, `watch`.** It sees which images your apps run on each node and follows pod changes during updates.
- **Pods, ephemeral containers: `patch`.** It has a node pull an image before anything is restarted. This is the fallback for an app with `imagePullPolicy: IfNotPresent`: its node starts the image that it has under the tag, until something makes it pull that tag again. Since 0.4 the same right is used for one dry run before an update, which asks whether such a pull container would be allowed in a pod of the app.
- **Events: `create`.** It tells you what it did, next to the app.
- **Nodes: `list`.** It knows the platforms of your nodes.
- **DaemonSets: `create`, `delete`, `list`, and pods: `create`, `list`, in its own namespace only** (new in 0.4). It has every node that an app may use pull the new image before anything is restarted, with a small DaemonSet that exists only for that time.

The manifest also has an [admission policy](#the-admission-policy). That is no right of the controller: with it the API server itself writes the exact image into the new pods of an app.

The [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces) gives the same rights without the one on nodes, in the namespaces you choose, and has no admission policy. The tables below have the details, and what stops when a right is taken away.

## The minimum

These three rules cover all supported workload kinds. They keep apps with `imagePullPolicy: Always` up to date. Apps with `IfNotPresent` are not updated with them, only reported (`PullNeeded`): for those the controller needs the right on ephemeral containers as well.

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
| Deployments, StatefulSets, DaemonSets: `patch` | Write the state annotation, and restart an app with an annotation on its pod template. Rollback can pin the image field to a prior digest. Later updates can remove a controller-owned pin. |
| ReplicaSets: `get` | Verify that the pod belongs to this ReplicaSet and the ReplicaSet belongs to this Deployment. If the read fails, the controller cannot verify the pod. |
| Pods: `list` | See which image the pods run, on which node and with which runtime, whether they are ready, and the names of their pull secrets. |

To give it only this, and only in the namespaces you choose, take the [namespaced install](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#only-a-few-namespaces). Omit the `watchtower-k8s-pull` Role and RoleBinding from this install. Keep the three rules above in the application Role and add `--pull-first=false` to its `args`. The price: apps with `IfNotPresent` are no longer updated. An app with `Always` gets its new image only when its pods are replaced, so some apps are away for that long. DNS servers are only reported, and there are no Events.

### What `patch` means

Kubernetes cannot limit it to a few annotations. Whoever may patch a workload can stop it, or let it run any image with every Secret and ServiceAccount of its namespace. Such a pod can also get root rights on its node, unless the namespace has a [Pod Security level](https://kubernetes.io/docs/concepts/security/pod-security-standards/) (`baseline` or `restricted`) that forbids it. The right on ephemeral containers is about as strong.

So whoever takes over this controller controls every namespace it has these rights for. With `install.yaml` that is the whole cluster, also `kube-system`: `--exclude-namespaces` is a setting, not a limit on the right. Therefore:

- Give only cluster admins access to the namespace `watchtower-k8s`.
- Use the namespaced install when you need the controller in a few namespaces only.
- Keep the fixed version of the release manifest, unless you accept the same for whoever publishes its image: with a moving tag the controller [updates itself](https://github.com/Paulus1337/Watchtower-K8s/wiki/Install#update-watchtower-k8s-itself), and whoever can push that tag gets these rights.

## What the manifests add

Each of these rights is for one thing, and the last column says what stops without it. Applying `install.yaml` again, as for an update, brings back a right that you took away:

| Right | What you get for it | Without it |
| --- | --- | --- |
| Workloads: `watch` | Request labels and rollout changes wake it. | It falls back to scheduled checks. |
| Pods: `watch` | Pod changes can wake it. | Workload changes and scheduled checks still report progress. |
| Pods, ephemeral containers: `patch` | Apps with `IfNotPresent` are updated: every node that has pods of the app pulls the tag again through a short-lived pull container, and then the app is restarted. And for every app, the nodes pull the new image before anything is restarted. | Without a working admission policy, apps with `IfNotPresent` are only reported (`PullNeeded`). On Kubernetes 1.36 or newer, exact images can still work with the policy, the pull Role and `--pull-first=false`. Apps with `Always` are updated without that step: one that stops before it starts again, such as a DaemonSet or a Deployment with `Recreate`, is away while its node pulls. DNS servers are only reported. Set `--pull-first=false` as well, or the controller goes on asking for the pull, at most once a day for each app, and the log says `pull refused`. |
| DaemonSets: `create`, `delete`, `list`, and pods: `create`, `list`, in the namespace `watchtower-k8s` only (own Role `watchtower-k8s-pull`) | Every node that an app may use pulls the new image before anything is restarted, also a node where the app does not run at the moment. It needs Kubernetes 1.36 or newer, for apps with `Always` 1.35. And the controller can see whether the [admission policy](#the-admission-policy) works: it sends the API server a pod as a dry run, which creates nothing. | New images are pulled only on the nodes where the app runs, through the pull containers above, and an app with `IfNotPresent` can start an older image on another node. The log says so once: `no pull on every node`. |
| Events: `create` | The messages show up in `kubectl get events`, next to the app. | They are still in the log and go to your webhook. The log says `event not sent`. |
| Nodes: `list` (own ClusterRole `watchtower-k8s-nodes`) | It knows the platforms of your nodes. | Set `--platforms`, for example `--platforms=linux/amd64`, and delete this ClusterRole and its binding. |
| Secrets: `get`, by name (`rbac-pull-secrets.yaml`, not installed by default) | It checks private images with your pull secrets, only with `--pull-secrets`. | Private images are not checked, unless you set up [another way](https://github.com/Paulus1337/Watchtower-K8s/wiki/Registries). |

Both manifests grant ReplicaSet reads by name, workload and pod watches, ephemeral container patches and Event creation. The standard
install grants them cluster-wide. The namespaced install grants them in each selected namespace. Both grant the
pull Role only in the controller namespace. Only the standard install grants node listing. Neither grants Secret
reads or eviction rights by default.

For example, without the right to list nodes:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_PLATFORMS=linux/amd64
kubectl delete clusterrolebinding,clusterrole watchtower-k8s-nodes
```

**Only look, change nothing**: with `--dry-run` it needs no right to write at all. Remove `patch` from the first rule as well, and read in its log what it would update. Leave `--pull-first` on for that, or apps with `IfNotPresent` show up as `PullNeeded`.

### The admission policy

An app with `imagePullPolicy: IfNotPresent` starts what its node has under the tag, and on a node where the app did not run before that can be an older image. On Kubernetes 1.36 and newer the manifest prevents it, with a [MutatingAdmissionPolicy](https://kubernetes.io/docs/reference/access-authn-authz/mutating-admission-policy/) and its binding. The controller writes the digest of the new image into the annotation `watchtower-k8s/approved` of the pod template, and the API server puts that digest behind the tag in every new pod. The image field of your app keeps its plain tag.

- It only looks at new pods with this annotation, and in those only at the containers with `IfNotPresent` whose image is the one of the annotation. Nothing else in the cluster is touched.
- When it cannot do its work, the pod starts as it would without it (`failurePolicy: Ignore`).
- The controller cannot change the policy. For `IfNotPresent` it tests a pod with a regular container and an
  init container by dry run in its own namespace. If either misses its expected digest, check the log for
  `no exact versions`. It can then use the containerd fallback. The probe does not test every app namespace.
- The manifest uses the stable `admissionregistration.k8s.io/v1` API for these two resources. On Kubernetes
  before 1.36, omit both objects to avoid `no matches for kind` errors.
- It is cluster-wide, so it is not in the namespaced install. An admin of the cluster can add it, once for all namespaces:

Use the file for your installed version. For example, after downloading the cluster-wide 0.4 release manifest,
apply just the two policy objects.

```sh
kubectl apply -l app.kubernetes.io/component=policy -f install.yaml
```

## Optional StatefulSet recovery

The [recovery example](https://github.com/Paulus1337/Watchtower-K8s/blob/main/deploy/rbac-statefulset-recovery.yaml) is separate from both installations. It allows a fresh read of the named pod and an eviction request for that name only, plus a list of disruption budgets in the same namespace. The controller also checks the node with its existing read access. Never bind this Role across namespaces. Review the [requirements and disruption risk](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#statefulset-recovery) first.

## What it never gets

- **Your Secrets.** It has no right to read or list them, except the pull secrets that you name yourself. Kubernetes does give it the whole manifest of an app, so a password that somebody wrote straight into an environment variable is in there. The controller does not use, log or send it, but such a password belongs in a Secret.
- **Direct creation or deletion of workloads outside its namespace.** Neither installation grants permission to create or delete pods, Deployments or Jobs there. By default it creates only Events there. The optional recovery Role adds a named eviction request that can cause Kubernetes to remove a pod. Kubernetes itself replaces the pods of an app that is updated. In its own namespace it creates the DaemonSets that pull an image, and deletes them again. That namespace has the Pod Security level `restricted`, so whatever is created there gets no root rights, no path of the node and no host network.
- **Commands, logs or connections.** Neither manifest grants `exec`, logs or port forwarding. An ephemeral
  container patch can run code in a pod. Watchtower uses a command path under `/proc` to pull the image without
  starting its program. Pods in the pull DaemonSet run the controller in wait mode. They mount the target image
  read-only and receive no service account token. Their NetworkPolicy denies ingress and egress when enforced.
- **Anything else in the cluster.** No ConfigMaps, Services, volumes, Namespaces, ServiceAccounts, Roles or Leases.
- **The machines behind your nodes.** Its own pod has no Docker or containerd socket, no host path and no host network. The nodes pull images themselves, as always. The controller runs as a normal user, without capabilities, in a read-only container.
- **An open port.** Nothing connects to it, it only makes connections itself: [what it talks to](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy).

The standard manifests allow outbound [Kubernetes watches](https://kubernetes.io/docs/reference/using-api/api-concepts/#efficient-detection-of-changes) on Deployments, StatefulSets, DaemonSets and pods. No port opens. The controller never watches Secrets. During an update it follows one workload by name and one set of pods by namespace and selector at a time.

After a successful scan the controller watches workload metadata for `update-now` and `check-now`. It uses up to six request watches and rotates through larger namespace lists. Missing or broken watches, deferred requests and failed reads can trigger a filtered list after 30 seconds. Dry runs and one-shot runs skip the request watches and fallback lists.

## Check it yourself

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

Every ServiceAccount in a cluster has the lines with `selfsubject`, those with a path, and in newer versions of Kubernetes `clustertrustbundles` (public certificates). A line `*.*` with `[*]` means that it may do everything, see below.

### Does your cluster enforce these rights?

RBAC rules only control access when the API server uses the RBAC authorizer. Other enabled authorizers can
also grant access. Check a ServiceAccount that should have no access to Secrets.

```sh
kubectl auth can-i list secrets --as=system:serviceaccount:default:default -A
```

A `no` rules out this particular cluster-wide list request. A `yes` warrants checking the account's role bindings
and the cluster's authorization configuration. Neither answer alone tells you whether RBAC is enabled.
On a self-managed API server, review its authorization configuration file or the `--authorization-mode` flag.
