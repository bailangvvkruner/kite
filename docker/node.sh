#!/bin/sh
# Installs the pinned Node, and pnpm with it, into /usr/local.
#
# Sourced rather than run, by the three stages that need Node: the admin's, the
# build's and the suite's. The three have to agree about the version, and the one
# line that enforces that -- comparing what the tarball holds with what was asked
# for -- is the one that would otherwise be copied three times and fixed twice.
#
#   . /usr/local/lib/kite/node.sh
#   install_node
#
# Node comes from the official tarball rather than from a `node:` image, because
# every stage here is already Debian: a second base would be a second libc in one
# build, and the tarball is the same bytes with no image to pull.
#
# NODE_MIRROR empty means nodejs.org. The default here is the mirror, because
# measured from the node this image is built on the official host delivers
# 30 MB at about 1 MB/s and the mirror at about 15 MB/s.
set -eu

NODE_VERSION="${NODE_VERSION:-22.19.0}"
PNPM_VERSION="${PNPM_VERSION:-10.11.1}"
NODE_MIRROR="${NODE_MIRROR:-https://mirrors.cloud.tencent.com/nodejs-release}"
NPM_REGISTRY="${NPM_REGISTRY:-https://registry.npmmirror.com}"

install_node() {
    case "$(dpkg --print-architecture)" in
        amd64) node_arch=x64 ;;
        arm64) node_arch=arm64 ;;
        *)
            echo "no Node tarball for $(dpkg --print-architecture)" >&2
            return 1
            ;;
    esac

    url="${NODE_MIRROR:-https://nodejs.org/dist}/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${node_arch}.tar.xz"
    echo "fetching $url"
    curl -fsSL --retry 3 -o /tmp/node.tar.xz "$url"
    tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1
    rm -f /tmp/node.tar.xz

    # A mirror that serves yesterday's release is a mirror that would quietly
    # give this image a different admin and a different browser, so the version
    # is read back rather than assumed.
    got="$(node --version | sed 's/^v//')"
    if [ "$got" != "$NODE_VERSION" ]; then
        echo "expected node $NODE_VERSION, the tarball holds $got" >&2
        return 1
    fi

    npm config set registry "$NPM_REGISTRY" --global
    npm install --global --no-fund --no-audit "pnpm@${PNPM_VERSION}"
    node --version
    pnpm --version
}
