**Public images** need no setup. The controller asks without an account, as your nodes do. This works for Docker Hub, GitHub (ghcr.io), Quay, GitLab, Harbor and every other registry that follows the standard protocol, also one of your own.

For the rest, pick what fits:

| You have | Use |
| --- | --- |
| Private images, and pull secrets in the cluster | [Pull secrets](#pull-secrets) |
| Private images, and one account for all of them | [One file with credentials](#one-file-with-credentials) |
| A log line `credentials not sent to realm ...` | [Token services on another host](#token-services-on-another-host) |
| Your own registry at home or in the cluster | [Private addresses, private CA and plain HTTP](#private-addresses-private-ca-and-plain-http) |
| Images such as `localhost:32000/app` | [Node-local registries](#node-local-registries-such-as-the-microk8s-addon) |
| Nodes that pull through a mirror, or the code `NodeTag` | [Node-local registries](#node-local-registries-such-as-the-microk8s-addon), the last paragraph |
| `RateLimited` or `Budget` for Docker Hub | [Docker Hub rate limits](#docker-hub-rate-limits) |

## Pull secrets

When a private image has a pull secret in the cluster already, the controller can use that one. This is off by default, because it needs the right to read those Secrets. That right is given per namespace and per Secret, never for the whole cluster:

1. Download `rbac-pull-secrets.yaml` from the [release](https://github.com/Paulus1337/Watchtower-K8s/releases). Set the namespace (twice) and the names of the pull secrets under `resourceNames`, and apply it. Repeat this for each namespace.
2. Switch it on: `kubectl set env deployment/watchtower-k8s -n watchtower-k8s WATCHTOWER_PULL_SECRETS=true`

The controller reads only the Secrets that the pods of a followed app name, only those of the two docker config types, and uses them only for apps of the same namespace. They are dropped after each run.

## One file with credentials

With `--auth-file` the controller gets its own credentials and needs no right to read Secrets. [Settings that need a file](https://github.com/Paulus1337/Watchtower-K8s/wiki/Settings#settings-that-need-a-file) shows how to mount it. The file has the docker config format:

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

The file does not have to come from a Secret. The controller reads it again at every run, so anything that writes a `config.json` into a volume of its pod works: an init container that fetches the credential once, or a sidecar that renews it (Vault Agent, External Secrets, a CSI driver). No restart is needed when the file changes.

With the [Vault Agent injector](https://developer.hashicorp.com/vault/docs/platform/k8s/injector), these annotations on the pod template of the controller are enough. They add an init container that writes `/vault/secrets/config.json`:

```yaml
spec:
  template:
    metadata:
      annotations:
        vault.hashicorp.com/agent-inject: "true"
        vault.hashicorp.com/agent-pre-populate-only: "true"
        vault.hashicorp.com/role: watchtower-k8s
        vault.hashicorp.com/agent-inject-secret-config.json: secret/data/registry
        vault.hashicorp.com/agent-inject-template-config.json: |
          {{- with secret "secret/data/registry" -}}
          {"auths": {"harbor.example.com": {"username": "{{ .Data.data.username }}", "password": "{{ .Data.data.password }}"}}}
          {{- end -}}
    spec:
      containers:
        - name: watchtower-k8s
          env:
            - name: WATCHTOWER_AUTH_FILE
              value: /vault/secrets/config.json
```

Leave `agent-pre-populate-only` out to get the sidecar as well, which renews the file. An init container of your own works in the same way: give it and the controller one `emptyDir` volume (`medium: Memory`), let it write `config.json` there, and point `WATCHTOWER_AUTH_FILE` to it. The file must be readable for user 65532 and at most 4 MiB. The controller only reads it: it has no connection to Vault itself.

Your nodes need their own way to pull these images, as before: the pull secrets of the pods, or a login on the nodes.

## Token services on another host

Many registries send clients to a token service first. The controller gives credentials to that service only when it is on the same host and port as the registry, for Docker Hub and GitLab.com, or when you allow it. Otherwise it asks without them, and the log says `credentials not sent to realm <host>, see --realm-allow`. Examples:

- your own GitLab: `--realm-allow=registry.example.com=gitlab.example.com`
- private images on lscr.io: `--realm-allow=lscr.io=ghcr.io`

## Private addresses, private CA and plain HTTP

An image name is chosen by whoever may edit the workload. So that nobody can use the controller to reach into your network, it refuses every registry whose address is not public. Name your own registries, exactly as the image names write them, with the port if there is one:

| Your registry | Setting |
| --- | --- |
| has a private address (home network, cluster service) | `--private-registries=registry.example.lan:5000` |
| has a certificate from your own CA | `--ca-file` as well. The public CAs stay trusted. A self-signed certificate works in the same way, but only one that is marked `CA:FALSE`. The usual `openssl req -x509` makes one with `CA:TRUE`, which is refused: the log then says `CaUsedAsEndEntity`. |
| has no TLS | `--insecure-registries=registry.example.lan:5000`. It may have a private address too. Credentials are never sent to it. |

When the token service of such a registry is on another private host, name that host in `--private-registries` too, or in `--insecure-registries` when it has no TLS either. Certificate checks cannot be switched off. Loopback and link-local addresses and the API server of the cluster are refused also for the hosts in these lists.

## Node-local registries such as the MicroK8s addon

An image such as `localhost:32000/app:latest` is pulled by the node from itself. For the controller, `localhost` is its own pod. Tell it where that registry is inside the cluster. For the registry addon of MicroK8s:

```sh
kubectl set env deployment/watchtower-k8s -n watchtower-k8s \
  WATCHTOWER_REGISTRY_ENDPOINTS=localhost:32000=http://registry.container-registry.svc:5000
```

An endpoint may be `http` or `https` and may have any address, except that of the API server. Credentials are never sent to an endpoint.

The same setting points the controller to a mirror or a pull-through registry that your nodes use, for example `docker.io=https://mirror.example.com`. Do that when the mirror can be behind the registry: the controller then sees a tag as your nodes do. Otherwise a node can get an older image for a tag than the one that the controller asked for. An app with `IfNotPresent` is then not restarted, and is reported with the code `NodeTag` until a later try works or the tag changes.

## What is never done with credentials

They are never sent to another registry than the one they are for, never over plain HTTP, never to an endpoint of `--registry-endpoints` and never along with a redirect to another host. They are never written to a log line, an Event, a metric, an annotation or the webhook. A credential that a registry rejects is not tried again at once but after 1, 2, 4 and so on runs, so that your account is not locked.

## Docker Hub rate limits

Docker Hub limits pulls. In December 2026 its documentation says 100 per 6 hours for each address without an account and 200 with a free account.

- The check of a tag is a HEAD request, which does not count.
- Reading the content of an image (a GET of its manifest) counts as a pull. The controller does that once per new digest, once for each older digest that it finds in the pods, once per platform for an image that was loaded on a node by hand, and sometimes to check what a node pulled for a tag or to verify an update.
- It stops these requests when half of the pulls are used, so that the other half is left for your nodes. The first run on a cluster with many Docker Hub images can therefore need more than one round.
