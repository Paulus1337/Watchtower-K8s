**Public images** need no setup. Without matching credentials the controller asks anonymously. It works with
Docker Hub, GitHub (ghcr.io), Quay, GitLab, Harbor and other registries that support the same protocol.

For the rest, pick what fits:

| You have | Use |
| --- | --- |
| Private images, and pull secrets in the cluster | [Pull secrets](#pull-secrets) |
| Private images, and one account for all of them | [One file with credentials](#one-file-with-credentials) |
| Private images that must start on several nodes | [Private images on every node](#private-images-on-every-node) |
| A log line `credentials not sent to realm ...` | [Token services on another host](#token-services-on-another-host) |
| Your own registry at home or in the cluster | [Private addresses, private CA and plain HTTP](#private-addresses-private-ca-and-plain-http) |
| Images such as `localhost:5000/app` | [Node-local registries](#node-local-registries) |
| Nodes that pull through a mirror | [Node-local registries](#node-local-registries), the last paragraph |
| `RateLimited` or `Budget` for Docker Hub | [Docker Hub rate limits](#docker-hub-rate-limits) |

## Pull secrets

When a private image has a pull secret in the cluster already, the controller can use that one. This is off by default, because it needs the right to read those Secrets. That right is given per namespace and per Secret, never for the whole cluster:

1. Download `rbac-pull-secrets.yaml` from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases). Set the namespace (twice) and the names of the pull secrets under `resourceNames`, and apply it. Repeat this for each namespace.
2. Switch it on: `kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_PULL_SECRETS=true`

The controller reads only the Secrets that the pods of a followed app name, only those of the two docker config types, and uses them only for apps of the same namespace. They are dropped after each run. A Secret in which one `auth` value is not base64 of `user:password` is not used at all, as the kubelet does not use it either: the log says `pull secret not read` and names the registry of that entry.

## One file with credentials

With `WATCHTOWER_AUTH` (new in 0.4) or `--auth-file` the controller gets its own credentials and needs no right to read Secrets. The variable takes them [from a Secret](https://github.com/Paulus1337/Watchtower-K8s/wiki/Environment-variables#from-a-secret) with two commands; [Settings that need a file](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#settings-that-need-a-file) shows how to mount a file, which is read again in every run. Both have the docker config format:

```json
{"auths": {"ghcr.io": {"username": "example", "password": "a-token-that-may-only-read"}}}
```

- Use an account or token that may only read.
- For Docker Hub the key is `https://index.docker.io/v1/`.
- A `config.json` that uses a credential helper has no passwords in it and does not work; neither do identity tokens.
- These credentials are used for **every** followed app whose image is on that registry, see [Security and privacy](https://github.com/Paulus1337/Watchtower-K8s/wiki/Security-and-privacy#what-others-can-do-with-it).

Pull secrets come first, then the file. Entries are matched to image names in the way the kubelet does it, and without a match the controller asks without an account.

Registries that give out short-lived passwords through a cloud identity (Amazon ECR private registries, for example) work only with a credential that does not expire, or with a file that something renews for you, as below.

### Credentials from Vault or another secret store

Store the complete Docker config above as a **string** in a Vault KV v2 field named `config.json`. Use a JSON
encoder. Inserting a username or password directly into a quoted JSON template can break the file when the
value contains a quote or backslash.

With Vault Secrets Operator, sync that field into a Secret in the controller namespace. The example uses an
existing `VaultAuth` named `registry` there. Its Vault role needs read access to `secret/data/registry`.
The operator connects to Vault. Watchtower still runs in one container.

```yaml
apiVersion: secrets.hashicorp.com/v1beta1
kind: VaultStaticSecret
metadata:
  name: registry-auth
  namespace: watchtower-k8s
spec:
  vaultAuthRef: registry
  type: kv-v2
  mount: secret
  path: registry
  refreshAfter: 5s
  destination:
    create: true
    name: registry-auth
    transformation:
      excludeRaw: true
```

Mount the Secret as a directory. This is a patch for the controller Deployment.

```yaml
spec:
  template:
    spec:
      securityContext:
        fsGroup: 65532
      volumes:
        - name: auth
          secret:
            secretName: registry-auth
            defaultMode: 0440
      containers:
        - name: watchtower-k8s
          env:
            - name: WATCHTOWER_AUTH_FILE
              value: /auth/config.json
          volumeMounts:
            - name: auth
              mountPath: /auth
              readOnly: true
```

Watchtower reads the file again each run. Allow time for the operator and kubelet to deliver a change.
Avoid `subPath` for rotating credentials. The file must be readable by user 65532 and at most 4 MiB.

An [injected Vault Agent](https://developer.hashicorp.com/vault/docs/platform/k8s/injector) or another secret
store can also write the same file. Point `WATCHTOWER_AUTH_FILE` at its path. An init container alone writes
a snapshot. Recreate the pod for new credentials or use a sidecar to refresh the file.

Nodes still need their own pull credentials, such as the app's pull secrets or a login on the nodes.

## Private images on every node

The controller needs registry access to resolve tags. Kubernetes separately needs access to pull the exact image when a pod starts. A successful registry check cannot prove the node can pull the image.

Give the workload a matching `imagePullSecrets` entry in its namespace or use a node credential provider. Check every node pool where the workload may run, including standby nodes. Watchtower does not start helper pods or copy Secrets between namespaces.

[CronJobs](https://github.com/Paulus1337/Watchtower-K8s/wiki/How-it-works#cronjobs) and Deployments with assumed ownership do not supply pod credentials. For private registry checks, give Watchtower its own [read-only login](#one-file-with-credentials). Keep the workload's pull credentials in place.

Authorization applies per repository even if two repositories contain the same digest.

## Token services on another host

A registry may send the controller to a token service. The controller sends credentials only over HTTPS
to the same host and port, to `auth.docker.io` for `registry-1.docker.io`, to `gitlab.com` for
`registry.gitlab.com` or to a service you allow explicitly. Otherwise it asks anonymously. If access fails
because credentials were withheld, look for `credentials not sent to realm <host>, see --realm-allow`.

- your own GitLab: `--realm-allow=registry.example.com=gitlab.example.com`
- private images on lscr.io: `--realm-allow=lscr.io=ghcr.io`

## Private addresses, private CA and plain HTTP

An image name is chosen by whoever may edit the workload. So that nobody can use the controller to reach into your network, it refuses every registry whose address is not public. Name your own registries as the image names write them, with the port if there is one. For plain HTTP, listing a host without a port in `--insecure-registries` covers both `host` and `host:80`. Listing only `host:80` leaves images named without a port on HTTPS. Other ports must match exactly. Check the login and redirect hosts separately.

| Your registry | Setting |
| --- | --- |
| has a private address (home network, cluster service) | `--private-registries=registry.example.lan:5000` |
| has a certificate from your own CA | `--ca-file` or `WATCHTOWER_CA` as well. The public CAs stay trusted. A self-signed certificate works in the same way, but only one that is marked `CA:FALSE`. The usual `openssl req -x509` makes one with `CA:TRUE`, which is refused: the log then says `CaUsedAsEndEntity`. |
| has no TLS | `--insecure-registries=registry.example.lan:5000`. It may have a private address too. Credentials are never sent to it. |

When the token service of such a registry is on another private host, name that host in `--private-registries` too, or in `--insecure-registries` when it has no TLS either. Certificate checks cannot be switched off. Loopback and link-local addresses and the API server of the cluster are refused also for the hosts in these lists.

## Node-local registries

An image such as `localhost:5000/app:latest` is pulled by the node from itself. For the controller, `localhost` is its own pod. Tell it where that registry is inside the cluster, here the Service `registry` in the namespace `images`:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s \
  WATCHTOWER_REGISTRY_ENDPOINTS=localhost:5000=http://registry.images.svc:5000
```

`kubectl get services -A` shows the name, the namespace and the port of yours. For the registry addon of MicroK8s, for example, it is `localhost:32000=http://registry.container-registry.svc:5000`.

An endpoint may be `http` or `https` and may have any address, except that of the API server. A path prefix such as `/cache` is allowed. Leave out `/v2/`. The controller adds it and rejects an endpoint with a `v2` path segment. Credentials are never sent to an endpoint.

An endpoint such as `docker.io=https://mirror.example.com` lets Watchtower check the mirror that your nodes use. Ensure the mirror serves the selected digest on every required platform. If a node cannot pull a pinned digest, Kubernetes reports the pull failure. A different image behind the tag cannot satisfy the pin.

## What is never done with credentials

Watchtower never sends registry credentials over plain HTTP, to an endpoint in `--registry-endpoints` or
along a redirect to a different host. It keeps them out of log lines, Events, metrics, annotations and webhooks.

After a 401 that indicates a rejected login, Watchtower skips that credential at that service for 1, 2, 4
and then twice as many scans after each rejection, up to a day. It can still try a different credential.

## Docker Hub rate limits

Nodes behind the same address may share a pull limit. If many nodes pull the same image, consider giving
them a login or a mirror. A node selector or affinity can limit the nodes that an app uses.

Watchtower normally checks the tag with a HEAD request. Reading a manifest with GET can count as a pull.
That can be necessary even for a tag check if HEAD cannot supply a usable digest.

When the registry reports its remaining budget, Watchtower skips GET requests if fewer than 10 pulls or
less than half the advertised limit remain. Optional image labels need at least three quarters of the limit
remaining too. A skipped request reports `Budget`. An HTTP 429 reports `RateLimited`. The controller pauses
requests for 5 minutes by default, or between 1 and 60 minutes for a `Retry-After` value in seconds.
