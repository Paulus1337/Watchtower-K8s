# Security policy

Watchtower-K8s runs inside your cluster with the right to patch workloads: with `install.yaml` in every namespace, also in those that it leaves alone such as `kube-system`, and with `install-namespaced.yaml` only in the namespaces you choose. That right is powerful: whoever controls the controller can change what all those workloads run. Security problems are therefore taken seriously.

## Reporting a vulnerability

Do **not** open a public issue for security problems. Report them privately through [GitHub private vulnerability reporting](https://github.com/Paulus1337/Watchtower-K8s/security/advisories/new).

Please include the version, what you observed and how to reproduce it. Never include registry credentials, tokens, kubeconfig files or internal host names.

You get an answer as soon as the maintainers can, and a fix is released before the details are published.

## Scope

In scope:

- A request to a registry, a token service or another address that the [documentation](https://github.com/Paulus1337/Watchtower-K8s/wiki) does not describe, or registry credentials sent anywhere else than the registry they were configured for and its token service.
- A credential, token or secret that shows up in a log line, an Event, a metric, the state annotation or a notification.
- A way for someone who can only edit workloads in one namespace to make the controller roll workloads in another namespace, read Secrets they cannot read themselves, or reach addresses inside the cluster or on the node.
- An undocumented change to workload annotations, request labels or image fields, including an unexpected digest pin.
- A pull container that runs code from the image or a rollout that bypasses a documented safeguard.
- A StatefulSet pod eviction without both recovery opt-ins or without the documented safety checks.
- A restart loop, or an update that is rolled although the rules of the documentation say it should wait or be skipped.
- Problems in the published container image, its signature, its provenance or the release process.

Out of scope: problems in Kubernetes, the container runtime, a registry or an image that Watchtower-K8s rolled. Report those to their own projects.

## Supported versions

Only the latest release receives fixes.
