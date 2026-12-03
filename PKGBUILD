# Private build: contains GameSir artwork. Do not publish.
pkgname=eyewall
pkgver=0.1.0
pkgrel=1
pkgdesc='Configurator for the GameSir Cyclone 2 controller'
arch=('x86_64')
url='https://github.com/SnoozeWalknn/eyewall'
license=('LicenseRef-UNLICENSED')
depends=('gcc-libs' 'glibc' 'libxkbcommon' 'wayland' 'libglvnd')
makedepends=('cargo')
options=('!lto')
source=("$pkgname::git+ssh://git@github.com/SnoozeWalknn/eyewall.git#tag=v$pkgver")
sha256sums=('SKIP')

prepare() {
  cd "$pkgname"
  export RUSTUP_TOOLCHAIN=stable
  cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
  cd "$pkgname"
  export RUSTUP_TOOLCHAIN=stable
  export CARGO_TARGET_DIR=target
  cargo build --release --locked -p eyewall
}

check() {
  cd "$pkgname"
  export RUSTUP_TOOLCHAIN=stable
  cargo test --locked --workspace
}

package() {
  cd "$pkgname"
  install -Dm755 target/release/eyewall "$pkgdir/usr/bin/eyewall"
  install -Dm644 packaging/eyewall.desktop "$pkgdir/usr/share/applications/eyewall.desktop"
  install -Dm644 packaging/icon.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/eyewall.svg"
  install -Dm644 packaging/70-gamesir.rules "$pkgdir/usr/lib/udev/rules.d/70-gamesir.rules"
}
