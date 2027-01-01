#!/bin/sh
# Install or update a Couchline server on 64-bit Linux with systemd.
#
#   curl -fsSL https://<your release host>/install.sh | sudo sh -s -- --domain watch.example.com
#   curl -fsSL https://<your release host>/install.sh | sudo sh -s -- --public-host 203.0.113.5
#
# Re-running it updates the binaries and keeps keys, certificates and rooms.
# The admin panel listens on loopback port 47481 by default.
set -eu

COUCHLINE_REPO=${COUCHLINE_REPO:-}            # owner/name on GitHub, set by the release workflow
COUCHLINE_VERSION=${COUCHLINE_VERSION:-latest}
LIVEKIT_VERSION=${LIVEKIT_VERSION:-1.14.0}
PREFIX=/opt/couchline
DATA=/var/lib/couchline

domain="" public_host="" name="" turn_port=443 admin_port=47481
while [ $# -gt 0 ]; do
    case "$1" in
        --domain) domain=$2; shift 2 ;;
        --public-host) public_host=$2; shift 2 ;;
        --name) name=$2; shift 2 ;;
        --turn-udp-port) turn_port=$2; shift 2 ;;
        --admin-port)
            [ "$#" -ge 2 ] || { echo "Missing port after --admin-port." >&2; exit 2; }
            admin_port=$2
            shift 2
            ;;
        --repo) COUCHLINE_REPO=$2; shift 2 ;;
        -h|--help) sed -n '2,8p' "$0"; exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
done

fail() { echo "Error: $*" >&2; exit 1; }
case "$admin_port" in
    ''|0*|*[!0-9]*) fail "--admin-port must be between 1 and 65535." ;;
esac
[ "${#admin_port}" -le 5 ] && [ "$admin_port" -le 65535 ] || fail "--admin-port must be between 1 and 65535."
[ "$(id -u)" -eq 0 ] || fail "run as root (sudo)."
command -v systemctl >/dev/null || fail "systemd is required."
[ -n "$COUCHLINE_REPO" ] || fail "set --repo owner/name (the GitHub repository with Couchline releases)."
case "$(uname -m)" in
    x86_64|amd64) arch=amd64 ;;
    aarch64|arm64) arch=arm64 ;;
    *) fail "unsupported CPU $(uname -m); need x86_64 or arm64." ;;
esac

if [ -z "$domain" ] && [ -z "$public_host" ]; then
    public_host=$(curl -fsS4 --max-time 5 https://api.ipify.org || true)
    [ -n "$public_host" ] || fail "could not detect the public IP; pass --public-host or --domain."
    echo "Using public IP $public_host (no domain, so the app pins a self-signed certificate)."
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

download() { curl -fL --retry 3 --proto '=https' -o "$work/$2" "$1"; }

if [ "$COUCHLINE_VERSION" = latest ]; then
    base="https://github.com/$COUCHLINE_REPO/releases/latest/download"
else
    base="https://github.com/$COUCHLINE_REPO/releases/download/v$COUCHLINE_VERSION"
fi
echo "Downloading couchline-server…"
download "$base/couchline-server-linux-$arch.tar.gz" couchline.tar.gz
download "$base/SHA256SUMS" couchline.sums
(cd "$work" && grep " couchline-server-linux-$arch.tar.gz\$" couchline.sums | sed "s/ couchline-server-linux-$arch.tar.gz\$/ couchline.tar.gz/" | sha256sum -c -) \
    || fail "couchline-server checksum mismatch."

echo "Downloading LiveKit $LIVEKIT_VERSION…"
lk="livekit_${LIVEKIT_VERSION}_linux_${arch}.tar.gz"
download "https://github.com/livekit/livekit/releases/download/v$LIVEKIT_VERSION/$lk" livekit.tar.gz
download "https://github.com/livekit/livekit/releases/download/v$LIVEKIT_VERSION/checksums.txt" livekit.sums
(cd "$work" && grep " $lk\$" livekit.sums | sed "s/ $lk\$/ livekit.tar.gz/" | sha256sum -c -) \
    || fail "LiveKit checksum mismatch."

mkdir -p "$PREFIX/bin"
tar -xzf "$work/couchline.tar.gz" -C "$work"
tar -xzf "$work/livekit.tar.gz" -C "$work"
install -m 0755 "$work/couchline-server" "$PREFIX/bin/couchline-server"
install -m 0755 "$work/livekit-server" "$PREFIX/bin/livekit-server"

id couchline >/dev/null 2>&1 || useradd --system --home-dir "$DATA" --shell /usr/sbin/nologin couchline
install -d -m 0700 -o couchline -g couchline "$DATA"

if [ -n "$domain" ]; then
    host_args="-domain $domain" https_port=443
else
    host_args="-public-host $public_host" https_port=47443
fi
name_arg=""
[ -n "$name" ] && name_arg="-name '$(printf %s "$name" | sed "s/'//g")'"

cat > /etc/systemd/system/couchline.service <<EOF
[Unit]
Description=Couchline server (rooms, sync and voice)
After=network-online.target
Wants=network-online.target

[Service]
User=couchline
Group=couchline
ExecStart=$PREFIX/bin/couchline-server $host_args $name_arg -data $DATA -livekit-bin $PREFIX/bin/livekit-server -turn-udp-port $turn_port -admin-port $admin_port
Restart=always
RestartSec=2
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
ReadWritePaths=$DATA
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
EOF

open_ports() {
    tcp="$https_port 7881" udp="$turn_port 50000:60000"
    [ -n "$domain" ] && tcp="$tcp 80"
    if command -v ufw >/dev/null && ufw status | grep -q "Status: active"; then
        for p in $tcp; do ufw allow "$p/tcp" >/dev/null; done
        for p in $udp; do ufw allow "$p/udp" >/dev/null; done
        echo "Opened ports in UFW."
    elif command -v firewall-cmd >/dev/null && firewall-cmd --state >/dev/null 2>&1; then
        for p in $tcp; do firewall-cmd --quiet --permanent --add-port="$p/tcp"; done
        for p in $udp; do firewall-cmd --quiet --permanent --add-port="$(echo "$p" | tr : -)/udp"; done
        firewall-cmd --quiet --reload
        echo "Opened ports in firewalld."
    fi
}
open_ports

systemctl daemon-reload
systemctl enable --quiet couchline
systemctl restart couchline

echo "Waiting for the server…"
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
    link=$(journalctl -u couchline --since "-2min" -o cat 2>/dev/null | sed -n 's/.*share this server link.*link="\{0,1\}\([^" ]*\).*/\1/p' | tail -1)
    [ -n "$link" ] && break
    sleep 1
done
[ -n "$link" ] || fail "the server did not start. Check: journalctl -u couchline"

cat <<EOF

Couchline server is running.

Server link (publish it, or paste it into the app under "Add server"):
  $link

Show it again any time:
  sudo cat $DATA/server-link.txt
or open https://<this server>$( [ "$https_port" = 443 ] || printf ':%s' "$https_port")/ in a browser.

Open these ports in your hosting provider's firewall if it has one:
  TCP $https_port$( [ -n "$domain" ] && printf ', 80'), 7881   UDP $turn_port, 50000-60000
EOF

cat <<EOF

The admin panel is available over an SSH tunnel. Run this from your computer:
  ssh -N -L 127.0.0.1:$admin_port:127.0.0.1:$admin_port YOUR_SSH_HOST

Open http://127.0.0.1:$admin_port/ and sign in as admin.
Read the password on the server:
  sudo cat $DATA/admin-password.txt
EOF
