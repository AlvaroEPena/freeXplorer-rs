# Compilar, instalar y probar

[English](../BUILDING.md) · **Español**

## Qué necesitas

Necesitas [Rust](https://rustup.rs) **1.95 o más reciente** (el egui 0.37 de la ventana lo pide) y un enlazador de C. Una
compilación de solo el núcleo en Linux necesita poco más; el workspace completo (incluida la interfaz gráfica) también requiere
las bibliotecas de desarrollo que se indican abajo. Windows y macOS necesitan herramientas específicas para el montaje.

| | para compilar | para ejecutar |
|---|---|---|
| **Windows 10/11 x64; Windows 11 ARM64** | Visual Studio Build Tools (la carga de trabajo de C++) y [LLVM](https://github.com/llvm/llvm-project/releases) (`winget install LLVM.LLVM`), que los enlaces a WinFsp usan mientras compilan. Si la compilación no lo encuentra, pon `LIBCLANG_PATH` apuntando a su carpeta `bin` | el [Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) 2015-2022 para la arquitectura correspondiente (instala el paquete x64 o ARM64, según el caso), un controlador gráfico con OpenGL 2, y [WinFsp](https://winfsp.dev) solo para montar (`winget install WinFsp.WinFsp`, o el botón *Install driver`). WinFsp admite ARM64 nativo |
| **Linux** | Para el workspace completo en Debian/Ubuntu: `sudo apt install build-essential pkg-config libssl-dev libgl1-mesa-dev libwayland-dev libx11-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev`. Una compilación de solo el núcleo necesita menos paquetes. Este proyecto no necesita cabeceras de desarrollo de FUSE para compilar su dependencia `fuser`. | FUSE 3 para montar (`sudo apt install fuse3`; el botón *Install driver* lo hace con apt, dnf, pacman o zypper). La ventana también necesita un escritorio con OpenGL funcional. Los botones *Browse...* usan el diálogo de archivos de tu escritorio (`xdg-desktop-portal`): sin él no hacen nada, y puedes escribir la ruta |
| **macOS** | las herramientas de línea de comandos de Xcode, [macFUSE](https://macfuse.github.io) y `pkg-config` (`brew install pkgconf`), porque la biblioteca de montaje busca macFUSE mientras compila | macFUSE, que necesita tu aprobación en Ajustes del Sistema y un reinicio |

WinFsp se carga al montar y no hace falta para arrancar el programa ni para nada más.

## Compilar

Para clonar un fork, sustituye `TU-USUARIO` por el nombre de tu cuenta de GitHub. Para compilar el proyecto original,
clona `https://github.com/AlvaroEPena/freeXplorer-rs.git`.

```
git clone https://github.com/TU-USUARIO/freeXplorer-rs.git
cd freeXplorer-rs
cargo build --release
```

Eso crea dos programas en `target/release/`:

- `freexplorer-rs` (`freexplorer-rs.exe`), el [programa de línea de comandos](CLI.md)
- `freexplorer-rs-gui`, la [ventana](GUI.md)

Para compilar solo uno: `cargo build --release -p freexplorer-rs` o `cargo build --release -p freexplorer-rs-gui`.
No hay instalador: los programas son archivos sueltos.

## Instalar

**Windows:** copia los dos `.exe` donde quieras.

**Linux,** para tu propio usuario, con la ventana en el menú de aplicaciones, su icono y el manual:

```
install -Dm755 target/release/freexplorer-rs-gui ~/.local/bin/freexplorer-rs-gui
install -Dm755 target/release/freexplorer-rs ~/.local/bin/freexplorer-rs
install -Dm644 packaging/freexplorer-rs-gui.desktop ~/.local/share/applications/freexplorer-rs-gui.desktop
install -Dm644 crates/fx-gui/assets/icon.png ~/.local/share/icons/hicolor/256x256/apps/freexplorer-rs.png
install -Dm644 man/freexplorer-rs.1 ~/.local/share/man/man1/freexplorer-rs.1
install -Dm644 man/freexplorer-rs-gui.1 ~/.local/share/man/man1/freexplorer-rs-gui.1
install -Dm644 man/es/man1/freexplorer-rs.1 ~/.local/share/man/es/man1/freexplorer-rs.1
install -Dm644 man/es/man1/freexplorer-rs-gui.1 ~/.local/share/man/es/man1/freexplorer-rs-gui.1
```

`~/.local/bin` tiene que estar en tu `PATH`. Usa `/usr/local/bin`, `/usr/share/applications`, `/usr/share/icons/...` y
`/usr/local/share/man/man1` (y `/usr/local/share/man/es/man1`) con `sudo` para instalarlo para todos los usuarios. Con
`LANG=es_ES.UTF-8`, `man freexplorer-rs` muestra la página en español.

### Usarlo sin root (Linux)

Abrir un disco real necesita permiso sobre su archivo de dispositivo (`/dev/sdb`), y root lo tiene. No hace falta ejecutar
toda la ventana como root por eso: da acceso a un grupo al único disco que usas, añádete a él y arranca la ventana o la
línea de comandos como tu usuario. En Linux ninguna pide más. `packaging/70-freexplorer-rs.rules` es una plantilla, con todas
las reglas comentadas a propósito. La versión corta:

```
sudo groupadd --system xbox360
sudo usermod -aG xbox360 "$USER"          # y luego cierra sesión y vuelve a entrar
udevadm info --query=property --name=/dev/sdb | grep -E 'ID_SERIAL_SHORT|ID_VENDOR_ID|ID_MODEL_ID'
# pon el número de serie (o el fabricante y modelo del adaptador) en una regla del archivo, y luego
sudo install -m 644 packaging/70-freexplorer-rs.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=block
```

Ojo con lo que abres: quien esté en ese grupo puede leer y escribir cada byte del disco que cumpla la regla, así que haz que
coincida con tu disco Xbox (su número de serie) y no con todos los discos. El programa sigue negándose a tocar un disco con
sistemas de archivos montados, que toma por un disco del PC. `list --scan` solo mira dentro de los discos si es root, pero
`info disk:sdb` y todo lo demás funcionan con el grupo. El montaje pasa por FUSE, que un usuario normal puede usar
(`fusermount3`), con una carpeta de montaje que sea tuya.

## Comprobar tu compilación

El trabajo de GitHub Actions en Linux ejecuta estas tres comprobaciones en cada push y pull request. También puedes ejecutarlas localmente antes de enviar un cambio:

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Las pruebas son más de quinientas. Algunas conviene conocerlas:

- `fx-core` tiene una unidad simulada que solo acepta accesos de sectores de 4096 bytes (`StrictSectors`) y cuenta los que no
  están alineados, y pasa por ella el formateo, los archivos, `fsck`, `put` y `get`, las copias de seguridad y los cambios de
  prueba. La línea de comandos tiene el mismo tipo de unidad, entregada a los comandos reales (`put`, `get`, `mkdir`, `mv`,
  `rm`, `label`, `fsck`, `format`, `backup`, `restore`) por un gancho que solo existe en las pruebas, así que el programa
  que se prueba es el mismo que se distribuye.
- Una prueba daña volúmenes al azar (cadenas rotas, tamaños incorrectos, nombres imposibles, carpetas pisadas...) y
  comprueba que `fsck --fix` termina, no deja errores, no pregunta nada la segunda vez y conserva todos los archivos que el
  daño no tocó. Mira 120 volúmenes por defecto; `FX_REPAIR_SEEDS=20000 cargo test -p fx_core random_damage` mira 20000.
- Las pruebas que montan un volumen por FUSE solo cuentan donde se puede usar FUSE, y se saltan solas en otro caso.

**Cobertura.** Instala [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) (`cargo install cargo-llvm-cov`, más
`rustup component add llvm-tools-preview`) y ejecuta `scripts/coverage.sh`, o `scripts/coverage.sh --html` para un informe que
abrir en el navegador.

**Fuzzing.** `fuzz/` tiene objetivos de `cargo-fuzz` para el escáner, el lector de volúmenes y la reparación, el lector de
archivos de cambios y el lector de preferencias. Mira [fuzz/README.es.md](../../fuzz/README.es.md).

**Otros sistemas y arquitecturas.** CI comprueba todo el workspace en runners ARM64 nativos de Linux y Windows, además
de los trabajos x64. El destino de Release para Windows ARM64 es `aarch64-pc-windows-msvc`; tanto los enlaces de WinFsp
como WinFsp disponen de una biblioteca ARM64. El trabajo de CI en macOS solo comprueba `fx_core` y `fx_platform`; el
workflow de Release, activado por una etiqueta, instala macFUSE e intenta compilar todo el proyecto tanto para Intel como
para Apple Silicon. Son comprobaciones de compilación, no pruebas de ejecución con discos físicos ni de todas las
combinaciones de escritorio y controlador en hardware ARM.

**Con hardware real.** Las pruebas usan archivos de imagen y unidades simuladas.
[PHYSICAL_DISK_TEST_PLAN.es.md](../../PHYSICAL_DISK_TEST_PLAN.es.md) lista lo que todavía hay que probar con un
orden prudente.

## GitHub Actions

El repositorio incluye workflows en `.github/workflows/`. Si este proyecto es un fork de GitHub, activa Actions
desde la pestaña **Actions** del fork antes de esperar que se ejecuten los workflows; GitHub los deshabilita por defecto
en los forks. La [guía de GitHub](GITHUB.md) explica cómo publicar y mantener el fork.


- `ci.yml` ejecuta formato, Clippy y toda la batería de pruebas del workspace en Linux; comprueba que todo el workspace y sus objetivos de prueba compilan en Windows; y comprueba `fx_core` y `fx_platform` en macOS. El trabajo de macOS no compila ni ejecuta la capa de montaje de macFUSE.
- `fuzz.yml` ejecuta cada uno de los cuatro objetivos de `cargo-fuzz` durante una sesión limitada de 60 segundos cada semana. También puedes iniciarlo manualmente desde la pestaña **Actions** del repositorio. Si el fuzzing encuentra un fallo, el workflow sube la entrada que lo provoca como artefacto durante 14 días.
- `release.yml` se ejecuta al subir una etiqueta `v*`. Compila la CLI y la GUI para Linux x86_64 y ARM64, Windows x86_64 y ARM64, macOS Intel x86_64 y macOS Apple Silicon arm64; después publica seis archivos `.tar.gz` / `.zip` junto con sus sumas SHA-256. Ambas compilaciones de Linux usan runners Ubuntu 24.04 (glibc 2.39) para que las dos arquitecturas compartan la misma base; las distribuciones con una glibc más antigua podrían no ejecutar esos binarios. Una etiqueta con guion (por ejemplo, `v1.0.0-rc.1`) se publica como pre-release. El workflow comprueba que la versión de la etiqueta coincida con la del workspace en `Cargo.toml`.

Los paquetes de Release incluyen ambos programas y la documentación, pero no son instaladores. En macOS, la GUI se incluye como un paquete `.app` básico que se puede abrir desde Finder; en Linux y Windows se entrega como un ejecutable normal junto a la CLI. Windows puede necesitar el Visual C++ Redistributable; WinFsp solo es necesario para montar. Linux necesita FUSE 3 para montar. macOS necesita componentes compatibles de macFUSE para montar. Los binarios de macOS no están firmados ni notarizados; los de Windows no tienen firma Authenticode.

Estos trabajos se ejecutan en runners de GitHub y no acceden a discos Xbox físicos. No pueden validar el comportamiento del hardware, el reconocimiento por la consola ni la instalación y ejecución de WinFsp/FUSE/macFUSE. Un workflow en verde no sustituye el [plan de pruebas con discos físicos](../../PHYSICAL_DISK_TEST_PLAN.es.md).

## Si algo sale mal

| qué ves | qué hacer |
|---|---|
| la compilación no encuentra libclang (Windows) | instala LLVM y pon `LIBCLANG_PATH` apuntando a su carpeta `bin`. No hace falta para ejecutar el programa |
| falta `VCRUNTIME140.dll` | instala el Visual C++ Redistributable (mira la tabla de arriba) |
| un montaje falla con un mensaje del controlador | instala WinFsp / FUSE 3 / macFUSE (el botón *Install driver* lo hace donde puede) |
| `fusermount3: command not found`, o `/dev/fuse` no está permitido | instala `fuse3`; la ventana avisa cuando el usuario no tiene permiso para usar FUSE |
| «the system won't let this program open disk ...» | ejecútalo como administrador o con `sudo`, o da acceso a tu usuario con la regla de udev de arriba |
| *Browse...* no hace nada (Linux) | no hay `xdg-desktop-portal`; escribe la ruta |
| «refusing to open ... read/write: fsck found N structural error(s)» | el volumen está dañado: saca tus archivos (`get`) y luego usa `fsck --fix`, mejor con `--diff` antes |

## Cómo está organizado el código

| crate | qué es |
|---|---|
| `crates/fx-core` | los dispositivos de bloques, el volumen FATX (`fatx/`: lectura, escritura, `check`, `repair`, `undelete`), el formateador, la estructura y el escáner de discos Xbox 360, las copias de seguridad, la copia de archivos y el archivo de cambios de prueba (`overlay.rs`). No sabe en qué sistema operativo está |
| `crates/fx-platform` | encuentra y abre los discos reales (Windows, Linux, macOS), instala el controlador de montaje y ata un disco a un archivo de cambios |
| `crates/fx-mount` | conecta un volumen con WinFsp, o con FUSE en Linux y macOS |
| `crates/fx-cli` | el comando `freexplorer-rs` |
| `crates/fx-gui` | la ventana, hecha con [egui](https://github.com/emilk/egui) |
| `fuzz/` | los objetivos de fuzzing y sus semillas (no forma parte del workspace) |
| `packaging/` | la plantilla de la regla udev y el archivo `.desktop` |
| `man/` | las páginas de manual (en inglés, y en español en `man/es/`) |

## Hecho con

Rust, con unos pocos crates pequeños: `chrono`, `sha2`, `lru`, `thiserror`, `getrandom` y `ctrlc` para el núcleo y la
herramienta de línea de comandos. La ventana está hecha con [egui](https://github.com/emilk/egui) mediante `eframe`, con
`egui_extras` y `rfd` para la tabla y los diálogos de archivos. En Windows el montaje usa `windows-sys` y el crate
[`winfsp`](https://crates.io/crates/winfsp). En Linux y macOS el montaje pasa por FUSE con el crate
[`fuser`](https://crates.io/crates/fuser), y `libc` y `plist` se encargan allí de los detalles de los discos. En Linux el
núcleo también usa `libc` para pedirle al sistema que olvide lo que recuerda de un disco, de modo que una comprobación
después de escribir lea lo que de verdad llegó. Los objetivos de fuzzing usan `libfuzzer-sys`, que no forma parte de lo que se
compila para usar.
