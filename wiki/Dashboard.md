# Watchtower alongside Kubernetes workloads

Watchtower-K8s is an independent Kubernetes add-on for container image updates. A cluster might use [Calico](https://docs.tigera.io/calico/latest/about/) for networking and network policy, [CoreDNS](https://kubernetes.io/docs/tasks/administer-cluster/coredns/) for service discovery and Watchtower-K8s to follow image tags. Watchtower works independently of both projects.

A single Rust controller checks image registries and requests workload changes through the Kubernetes API. Kubernetes manages rollouts, image pulls and readiness. An existing dashboard can read the same API and show **Watchtower** beside **Workloads**, **Pods**, **Services** and **Events**.

## What is running?

![Kubernetes Workloads tab showing the shop namespace, workload types, replica readiness and saved Watchtower state.](https://raw.githubusercontent.com/Paulus1337/Watchtower-K8s/main/wiki/images/workloads.png)

Kubernetes reports two of two replicas ready for `worker`. All six workloads in `shop` have reached their desired replica counts. That tells you the apps are ready. It does not tell you whether a tag has changed in the registry.

## Which images have changed?

![Watchtower tab for the same workloads showing the pending worker image, its cooldown and the current setup init container.](https://raw.githubusercontent.com/Paulus1337/Watchtower-K8s/main/wiki/images/watchtower.png)

In the same namespace, **Watchtower** shows why `worker` has not rolled out yet. The app container has a new candidate digest and is waiting for its cooldown. The `setup` init container is already current. Both keep `IfNotPresent`. The `metrics` DaemonSet has an available update in monitor-only mode.

The dashboard reads the workload's `watchtower-k8s/state` annotation for the last recorded image status. Its Pod template identifies app and init containers and their pull policies. If the controller loses write access, saved state can be older than the latest [scan summary](https://github.com/Paulus1337/Watchtower-K8s/wiki/Why-was-my-app-not-updated#read-the-scan-summary).

These static images show a read-only dashboard using real API data from a Kubernetes test cluster with synthetic workloads and simulated kubelets. The dashboard is separate from Watchtower-K8s. The controller needs no dashboard container, database or listening port.
