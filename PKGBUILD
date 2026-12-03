# Private build: contains GameSir artwork. Do not publish.
pkgname=kontrollerpad
pkgver=0.1.0
pkgrel=1
pkgdesc='Configurator for the GameSir Cyclone 2 controller'
arch=('x86_64')
url='https://github.com/SnoozeWalknn/KontrollerPad'
license=('LicenseRef-UNLICENSED')
depends=('gcc-libs' 'glibc' 'libxkbcommon' 'wayland' 'libglvnd')
makedepends=('cargo' 'git')
options=('!lto')
source=("$pkgname::git+ssh://git@github.com/SnoozeWalknn/KontrollerPad.git#tag=v$pkgver")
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
  cargo build --release --locked -p kontrollerpad
}

check() {
  cd "$pkgname"
  export RUSTUP_TOOLCHAIN=stable
  cargo test --locked --workspace
}

package() {
  cd "$pkgname"
  install -Dm755 target/release/kontrollerpad "$pkgdir/usr/bin/kontrollerpad"
  install -Dm644 packaging/kontrollerpad.desktop "$pkgdir/usr/share/applications/kontrollerpad.desktop"
  install -Dm644 packaging/icon.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/kontrollerpad.svg"
  install -Dm644 packaging/70-gamesir.rules "$pkgdir/usr/lib/udev/rules.d/70-gamesir.rules"
}
