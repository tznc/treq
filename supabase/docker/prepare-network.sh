#!/usr/bin/env bash
# Nested Docker (Cloud Agent VMs, DinD) often blocks inter-container TCP on
# custom bridges when bridge-nf-call-iptables=1. Call before compose up.
#
# The workaround changes the whole host: it turns off bridge netfilter and
# sets the FORWARD policy to ACCEPT, for every bridge, until reboot. So it
# only runs with TREQ_HOST_NETWORK_WORKAROUND=1, on a throwaway host.
set -euo pipefail

if [ "${TREQ_HOST_NETWORK_WORKAROUND:-}" != "1" ]; then
	echo "prepare-network: host firewall unchanged (set TREQ_HOST_NETWORK_WORKAROUND=1 on a nested-Docker VM)"
	exit 0
fi

echo "prepare-network: setting net.bridge.bridge-nf-call-ip{,6}tables=0 and iptables FORWARD policy ACCEPT on this host"
if [ -w /proc/sys/net/bridge/bridge-nf-call-iptables ] 2>/dev/null; then
	echo 0 >/proc/sys/net/bridge/bridge-nf-call-iptables || true
	echo 0 >/proc/sys/net/bridge/bridge-nf-call-ip6tables || true
elif command -v sysctl >/dev/null 2>&1; then
	sysctl -w net.bridge.bridge-nf-call-iptables=0 >/dev/null 2>&1 || true
	sysctl -w net.bridge.bridge-nf-call-ip6tables=0 >/dev/null 2>&1 || true
fi

# Some nested engines DROP unmatched FORWARD traffic.
if command -v iptables >/dev/null 2>&1; then
	iptables -P FORWARD ACCEPT 2>/dev/null || true
fi
