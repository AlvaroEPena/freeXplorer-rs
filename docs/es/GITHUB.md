# Publicar este proyecto como un fork en GitHub

[English](../GITHUB.md) · **Español**

Esta guía supone que quieres publicar tu trabajo como un fork del repositorio original, y no como un repositorio independiente. El repositorio de origen indicado en `Cargo.toml` es [AlvaroEPena/freeXplorer-rs](https://github.com/AlvaroEPena/freeXplorer-rs).

## 1. Crear el fork del repositorio original

1. Inicia sesión en [GitHub](https://github.com/).
2. Abre [el repositorio original freeXplorer-rs](https://github.com/AlvaroEPena/freeXplorer-rs).
3. Pulsa **Fork**, elige tu cuenta como propietario y crea el fork. Puedes conservar el nombre `freeXplorer-rs`.
4. Abre el nuevo repositorio y comprueba que GitHub lo identifica como un fork de `AlvaroEPena/freeXplorer-rs`.

Un fork es una copia alojada en GitHub que conserva su relación con el proyecto original. Subir un ZIP o crear un repositorio desde cero no conserva esa relación.

## 2. Clonar tu fork

En la página de tu fork, pulsa **Code** y copia la dirección HTTPS o SSH. En una terminal ejecuta el comando correspondiente, sustituyendo `TU-USUARIO` por tu nombre de cuenta de GitHub:

```sh
git clone https://github.com/TU-USUARIO/freeXplorer-rs.git
cd freeXplorer-rs
```

Si prefieres SSH, utiliza la dirección SSH que muestra GitHub. La copia local contiene una carpeta oculta llamada `.git`; guarda la conexión con tu repositorio de GitHub. **No la borres ni la reemplaces.**

## 3. Copiar los archivos actualizados dentro del clon

El ZIP de esta actualización contiene los archivos del proyecto, pero no el historial de Git. Extráelo en una carpeta temporal. Después copia el *contenido* de su carpeta `freeXplorer-rs-main` dentro de la carpeta clonada `freeXplorer-rs`, permitiendo sobrescribir archivos.

- Copia también los archivos ocultos del proyecto, especialmente `.github/`, `.gitignore` y `.gitattributes`.
- **No** copies una carpeta `.git` de otro proyecto ni borres la carpeta `.git` que ya existe en tu clon.
- Conserva la estructura raíz: `Cargo.toml`, `README.md`, `crates/`, `docs/`, `.github/` y las demás carpetas deben quedar directamente dentro de la raíz del repositorio.
- El árbol recibido también contiene dos archivos de 64 MiB llenos de ceros llamados `crates/fx-cli/test-device:to-4096` y `test-device:to-512`. Las pruebas Rust crean sus dispositivos simulados en memoria y no hacen referencia a esos archivos, por lo que `.gitignore` los excluye de los nuevos commits. Se conservan en el ZIP preparado; no los fuerces con `git add -f` salvo que hayas comprobado que los necesitas.

En Linux, si tienes instalado `rsync`, puedes copiar el árbol extraído con:

```sh
rsync -av --exclude='.git' /ruta/al/extraido/freeXplorer-rs-main/ /ruta/a/freeXplorer-rs/
```

Sustituye ambas rutas de ejemplo por las rutas reales. En Windows, utiliza el Explorador de archivos y activa **Elementos ocultos** antes de copiar.

## 4. Revisar, confirmar y subir los cambios

De vuelta en la terminal, dentro del clon:

```sh
git status --short
```

Revisa la lista. Debería mostrar los archivos añadidos o modificados. Si aparecen eliminaciones inesperadas, detente y comprueba que copiaste la carpeta correcta y que no quitaste archivos del proyecto.

Crea una rama de trabajo, confirma los cambios y súbela a tu fork:

```sh
git switch -c add-ci-and-bilingual-docs
git add -A
git commit -m "Add GitHub Actions and bilingual documentation"
git push -u origin add-ci-and-bilingual-docs
```

Después abre tu fork en GitHub. GitHub debería ofrecerte crear un pull request desde esa rama hacia la rama principal de tu fork. Revisa los archivos modificados y combina el pull request cuando estés conforme. También puedes confirmar directamente en la rama principal de tu fork, pero trabajar en una rama te permite revisar los cambios primero.

`origin` es el remoto de **tu fork**. Los comandos anteriores suben los cambios a tu fork, no al proyecto original.

## 5. Activar GitHub Actions en el fork

GitHub no ejecuta los workflows de un fork hasta que GitHub Actions esté habilitado para ese fork. Después de subir los archivos:

1. Abre tu fork en GitHub y selecciona **Actions**.
2. Si GitHub pregunta si permites los workflows, elige la opción para habilitarlos.
3. Abre el workflow **CI**. Se ejecuta al subir cambios, al crear pull requests y manualmente.
4. Abre **Scheduled fuzzing** y utiliza **Run workflow** para ejecutarlo manualmente por primera vez. Si GitHub indica que el workflow programado está deshabilitado, actívalo también desde la página de ese workflow.

El fuzzing está programado una vez por semana (domingo a las 05:23 UTC). GitHub deshabilita por defecto los workflows programados en los forks públicos, y estos workflows solo se ejecutan desde la rama principal configurada en el repositorio. Comprueba la pestaña Actions en lugar de asumir que la programación ya está activa.

### Qué comprueban los workflows

| Workflow | Cuándo se ejecuta | Qué hace |
|---|---|---|
| `CI` (`ci.yml`) | Push, pull request o ejecución manual | Linux x64: formato, Clippy y pruebas del workspace. Linux ARM64 y Windows x64/ARM64: compilan todo el workspace y los objetivos de prueba. macOS: comprueba `fx_core` y `fx_platform` (no la capa de montaje de macFUSE). |
| `Coverage` (`coverage.yml`) | Push, pull request o ejecución manual | Linux x64: ejecuta todo el workspace con `cargo llvm-cov` y escribe en la página de la ejecución un resumen (por crate y los archivos con menos cobertura). Sube informes HTML, LCOV, JSON y de texto como artefacto disponible durante 14 días. Poca cobertura indica código que las pruebas no recorren; no prueba por sí sola que haya un defecto. |
| `Scheduled fuzzing` (`fuzz.yml`) | Cada semana o manualmente | Ejecuta los cuatro objetivos de fuzzing durante una sesión limitada de 60 segundos cada uno. Si falla y existe una entrada que provoca el fallo, la sube como artefacto disponible durante 14 días. |
| `Release` (`release.yml`) | Al subir una etiqueta `v*` | Compila paquetes para Linux, Windows, macOS Intel y macOS Apple Silicon, calcula sumas SHA-256 y publica una Release de GitHub. Las etiquetas con guion se marcan como versiones preliminares. |

Una ejecución en verde significa que esas comprobaciones automatizadas pasaron en el runner de GitHub. **No** demuestra que los controladores de montaje funcionen en tiempo de ejecución ni que formatear, restaurar, reparar u otras operaciones de escritura sean seguras en un disco Xbox físico. Sigue el [plan de pruebas con discos físicos](../../PHYSICAL_DISK_TEST_PLAN.es.md).

## 6. Mantener el fork conectado al proyecto original

Para recibir con facilidad cambios futuros del repositorio original, añádelo como un segundo remoto. Ejecuta esto una sola vez desde tu clon local:

```sh
git remote add upstream https://github.com/AlvaroEPena/freeXplorer-rs.git
git remote -v
```

Deberías ver:

- `origin`: tu fork de GitHub (lectura y escritura).
- `upstream`: el repositorio original `AlvaroEPena/freeXplorer-rs` (normalmente solo lectura).

Para descargar cambios del proyecto original:

```sh
git fetch upstream
git switch main
git merge upstream/main
git push origin main
```

Si tu rama principal no se llama `main`, sustituye `main` por su nombre real. Git puede indicar que hay conflictos si ambos repositorios modificaron las mismas líneas; resuélvelos antes de confirmar y subir los cambios. No uses `git push upstream` salvo que tengas permiso y realmente quieras contribuir al repositorio original.

También puedes utilizar el botón **Sync fork** en la página del fork para actualizar su rama principal. Para cambios importantes, trabaja en una rama separada y abre un pull request hacia el repositorio original solo cuando quieras proponer tus cambios a sus responsables.

## 7. Actualizar la dirección del repositorio en los metadatos de Cargo

El workspace declara actualmente la dirección del repositorio original en el `Cargo.toml` raíz:

```toml
repository = "https://github.com/AlvaroEPena/freeXplorer-rs"
```

Después de crear tu fork, puedes cambiarla por la dirección de tu fork, por ejemplo `https://github.com/TU-USUARIO/freeXplorer-rs`. Sustituye el marcador por el nombre real de tu cuenta. Este dato es metadato del paquete; no configura los remotos de Git ni cambia la relación del fork en GitHub.

## Documentación útil de GitHub

- [Crear un fork](https://docs.github.com/es/pull-requests/how-tos/work-with-forks/fork-a-repo)
- [Configurar un remoto para un fork](https://docs.github.com/es/pull-requests/how-tos/work-with-forks/configuring-a-remote-repository-for-a-fork)
- [Sincronizar un fork](https://docs.github.com/es/pull-requests/how-tos/work-with-forks/syncing-a-fork)
- [Habilitar workflows en un fork](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)

## 8. Publicar una versión y sus ejecutables

Este fork utiliza un workflow que se activa al subir una etiqueta. La versión actual del workspace es `1.0.0-rc.2`;
la etiqueta de Git correspondiente es `v1.0.0-rc.2`. La `v` forma parte de la etiqueta, no de la versión de los paquetes
Cargo.

Después de incorporar los cambios de versión a `main`, crea y sube la etiqueta desde tu clon local:

```sh
git switch main
git pull --ff-only origin main
git tag -a v1.0.0-rc.2 -m "freeXplorer-rs 1.0.0-rc.2"
git push origin v1.0.0-rc.2
```

Al subir una etiqueta que comience con `v`, se inicia `.github/workflows/release.yml`. Compila ambos programas en modo
release mediante runners de GitHub y publica un archivo por destino:

| Destino del paquete | Runner de GitHub | Contenido |
|---|---|---|
| `linux-x86_64` | Ubuntu 24.04 x64 | Binarios CLI y GUI en un archivo `.tar.gz` |
| `linux-aarch64` | Ubuntu 24.04 ARM64 | Binarios CLI y GUI en un archivo `.tar.gz` |
| `windows-x86_64` | Windows Server 2025 x64 | Ejecutables CLI y GUI `.exe` en un archivo `.zip` |
| `windows-aarch64` | Windows 11 ARM64 | Ejecutables CLI y GUI `.exe` ARM64 nativos en un archivo `.zip` |
| `macos-x86_64` | macOS 15 Intel | Binario CLI y paquete `.app` de la GUI, ejecutable desde Finder, en `.tar.gz` |
| `macos-aarch64` | macOS 15 Apple Silicon | Binario CLI y paquete `.app` de la GUI, ejecutable desde Finder, en `.tar.gz` |

Cada paquete incluye la licencia, los avisos de terceros, ambos README, la documentación, las páginas de manual y los
archivos de empaquetado. Linux también incluye el icono de escritorio; macOS incluye un paquete `.app` básico para la GUI,
con icono y `Info.plist`. Junto a cada archivo se sube otro con su suma de comprobación `.sha256`. Ambas arquitecturas de
Linux se compilan en Ubuntu 24.04 (glibc 2.39) para compartir una base coherente; las distribuciones Linux con una glibc
más antigua podrían no ejecutar estos binarios.

Una etiqueta que contenga un guion, como `v1.0.0-rc.2`, se publica automáticamente como **pre-release**. Una etiqueta
como `v1.0.0` se publica como una Release normal. Antes de compilar, el workflow comprueba que la versión del `Cargo.toml`
raíz coincida con la etiqueta; antes de crear una nueva etiqueta, actualiza conjuntamente la versión del workspace, los
requisitos de versión de las dependencias internas por ruta y `Cargo.lock`. Las etiquetas son identificadores inmutables
de una publicación: utiliza una versión nueva para otra compilación en lugar de mover una etiqueta ya publicada.

Los runners de GitHub pueden compilar los seis destinos, pero no pueden probar estos binarios con un disco Xbox físico ni
validar todas las combinaciones de dispositivos y controladores ARM64. La versión de macOS no está firmada ni notarizada
y los ejecutables de Windows no tienen firma Authenticode. Los usuarios
de Windows pueden necesitar el Microsoft Visual C++ Redistributable; WinFsp solo es necesario para montar. En Linux se
necesita FUSE 3 para montar. En macOS se necesita una instalación compatible de macFUSE para montar. Consulta
[Compilación](COMPILAR.md) para conocer las dependencias de ejecución y los límites de validación de cada plataforma.

El workflow de Release requiere que GitHub Actions esté habilitado en el fork y que los ajustes de Actions del repositorio
permitan a los workflows crear Releases. Utiliza el `GITHUB_TOKEN` proporcionado por GitHub con `contents: write`; no
necesita un token personal ni secretos de firma.

## Actualizar dependencias Rust

Cuando cambies versiones o agregues/quites dependencias, ejecuta `cargo update`, revisa el diff de `Cargo.lock` y confirma ese archivo junto a los manifiestos. El workflow de Release utiliza `--locked`, así que fallará deliberadamente si el lockfile no está sincronizado. Después ejecuta `cargo fmt --all`, `cargo check --workspace --all-targets`, `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings`.
