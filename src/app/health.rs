use crate::kube::Pod;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

const NAME: &str = "kubernetes.default.svc";
const WAIT: Duration = Duration::from_secs(3);
const PODS: usize = 4;

pub trait Net {
    fn service(&self) -> Option<IpAddr>;
    fn resolve(&self, name: &str) -> Vec<IpAddr>;
    fn reach(&self, address: SocketAddr) -> bool;
}

pub struct Real {
    pub service: Option<IpAddr>,
}

impl Net for Real {
    fn service(&self) -> Option<IpAddr> {
        self.service
    }

    fn resolve(&self, name: &str) -> Vec<IpAddr> {
        let found = (name, 0).to_socket_addrs();
        found.map(|found| found.map(|address| address.ip()).collect()).unwrap_or_default()
    }

    fn reach(&self, address: SocketAddr) -> bool {
        let tried = TcpStream::connect_timeout(&address, WAIT);
        tried.map_or_else(|error| error.kind() == ErrorKind::ConnectionRefused, |_| true)
    }
}

pub fn units(net: &dyn Net, witnesses: &[(String, Vec<Pod>)]) -> Vec<(String, Option<bool>)> {
    let dns = net.service().map(|service| net.resolve(NAME).contains(&service));
    let reach = |(key, pods): &(String, Vec<Pod>)| {
        let open = pods.iter().filter(|pod| pod.ready && pod.port > 0);
        let found = open.filter_map(|pod| Some(SocketAddr::new(pod.ip.parse().ok()?, pod.port)));
        let found: Vec<SocketAddr> = found.take(PODS).collect();
        let reached = (!found.is_empty()).then(|| found.iter().all(|address| net.reach(*address)));
        (format!("reach/{key}"), reached)
    };
    [("dns".to_string(), dns)].into_iter().chain(witnesses.iter().map(reach)).collect()
}
