#!/usr/bin/env bash
# Test the actual release candidate as a package upgrade in a fresh environment.
set -euo pipefail

format=$1
previous=$(realpath "$2")
candidate=$(realpath "$3")
candidate_revision=${4:-1}
[[ "$candidate_revision" =~ ^[1-9][0-9]*$ ]]
first=("$previous"/*."$format")
second=("$candidate"/*."$format")
test "${#first[@]}" = 1
test "${#second[@]}" = 1
test -f "${first[0]}"
test -f "${second[0]}"
os_name=$( . /etc/os-release && printf '%s' "$PRETTY_NAME" )
printf '%s %s\n' "$os_name" "$(uname -m)"
if command -v "$PRODUCT" || command -v mantlume; then exit 1; fi
export PALIKOI_ATLAS_PACKS=''
previous_version=${PREVIOUS_VERSION:-$VERSION}
candidate_digest=$(sed -nE 's/^ *"standalone_binary_sha256": "([0-9a-f]+)".*/\1/p' "$candidate/build-info.json")
test "${#candidate_digest}" = 64

verify_installed() {
    local expected_version=$1
    local expected_application=$2
    local expected_digest=${3:-}
    local package_version
    if [[ $format == deb ]]; then
        package_version=$(dpkg-query -W -f='${Version}' "$PRODUCT")
    else
        package_version=$(rpm -q --queryformat '%{VERSION}-%{RELEASE}' "$PRODUCT")
    fi
    printf 'Installed %s %s, expecting %s\n' "$PRODUCT" "$package_version" "$expected_version"
    test "$package_version" = "$expected_version"
    if [[ -n "$expected_digest" ]]; then
        printf '%s  %s\n' "$expected_digest" "$(command -v "$PRODUCT")" | sha256sum -c
    fi
    local version
    version=$("$PRODUCT" --version)
    printf '%s\n' "$version"
    test "$version" = "${PRODUCT^} $expected_application"
    test "$(mantlume --version)" = "$version"
    "$PRODUCT" simulate --frames 9 | grep -o '"model":[^,]*'
    local replies
    replies=$(printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize"}' \
        '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
        '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_atlas_packs"}}' \
        | "$PRODUCT" mcp)
    printf '%s\n' "$replies"
    grep -Fq '"packs":[]' <<< "$replies"

}

case "$format" in
    deb)
        test "$(dpkg --print-architecture)" = "$NATIVE_ARCH"
        test "$(dpkg-deb -f "${second[0]}" Architecture)" = "$NATIVE_ARCH"
        previous_package=$(dpkg-deb -f "${first[0]}" Version)
        candidate_version=$(dpkg-deb -f "${second[0]}" Version)
        test "${candidate_version##*-}" = "$candidate_revision"
        dpkg --compare-versions "$previous_package" lt "$candidate_version"
        apt-get install -y "${first[0]}"
        verify_installed "$previous_package" "$previous_version"
        apt-get install -y "${second[0]}"
        verify_installed "$candidate_version" "$VERSION" "$candidate_digest"
        apt-get remove -y "$PRODUCT"
        test "$(dpkg-query -W -f='${db:Status-Status}' "$PRODUCT" 2>/dev/null || true)" != installed
        ;;
    rpm)
        test "$(uname -m)" = "$NATIVE_ARCH"
        test "$(rpm -qp --queryformat '%{ARCH}' "${second[0]}")" = "$NATIVE_ARCH"
        previous_package=$(rpm -qp --queryformat '%{VERSION}-%{RELEASE}' "${first[0]}")
        candidate_version=$(rpm -qp --queryformat '%{VERSION}-%{RELEASE}' "${second[0]}")
        test "${candidate_version##*-}" = "$candidate_revision"
        test "$previous_package" != "$candidate_version"
        dnf -y --disablerepo='*' install "${first[0]}"
        verify_installed "$previous_package" "$previous_version"
        dnf -y --disablerepo='*' upgrade "${second[0]}"
        verify_installed "$candidate_version" "$VERSION" "$candidate_digest"
        dnf -y --disablerepo='*' remove "$PRODUCT"
        if rpm -q "$PRODUCT"; then exit 1; fi
        ;;
    *) exit 2 ;;
esac
hash -r
if command -v "$PRODUCT" || command -v mantlume; then exit 1; fi
test ! -e "/usr/bin/$PRODUCT"
test ! -e /usr/bin/mantlume
echo 'Install, upgrade, and removal passed.'
