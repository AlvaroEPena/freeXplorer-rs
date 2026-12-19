# freeXplorer-rs

[English](README.md) · **Español**

Una reescritura de [freeXplorer](https://github.com/AlvaroEPena/freeXplorer) que no se queda atada a Windows. Lee y escribe discos duros de Xbox 360 (FATX/XTAF), los formatea, hace copias de seguridad, los repara, busca archivos borrados en ellos y los muestra como una unidad normal. Viene como una ventana y como un pequeño programa de línea de comandos, sin instalador.

Se escribió a partir de la documentación pública del sistema de archivos. No lleva código de ninguna otra herramienta.

**Candidata a lanzamiento del fork:** `1.0.0-rc.1` (pre-release). Los paquetes para cada sistema están en la sección **Releases** de este repositorio.

![freeXplorer-rs en modo claro](screenshots/light.png)

![freeXplorer-rs en modo oscuro](screenshots/dark.png)

## Qué hace

- **Navegar y copiar archivos** de un disco, de una imagen, de una memoria USB que preparó la consola, de una unidad de memoria o de un disco de kit de desarrollo: listar, copiar al PC y desde el PC (con comprobación releyendo), crear carpetas, borrar, mover y renombrar.
- **Montar** una partición como letra de unidad (Windows, con WinFsp) o como carpeta (Linux con FUSE, macOS con macFUSE), de solo lectura o de lectura y escritura, para que cualquier explorador de archivos pueda usarla.
- **Formatear** un disco como lo hace una consola, o solo su partición de compatibilidad con Xbox 1, y crear imágenes vacías para practicar.
- **Hacer y restaurar copias de seguridad** de un disco entero en un solo archivo verificado, incluso de un disco que está fallando: lo que no se puede leer se guarda como ceros, se informa, y la copia queda marcada como incompleta.
- **Probar los cambios antes.** Cada escritura puede ir a un archivo de cambios aparte en vez de al disco, para revisarlo, aplicarlo detrás de una copia verificada o tirarlo. El archivo sirve para el mismo disco por otro puerto o adaptador, con sectores de 512 o de 4096 bytes.
- **Comprobar y reparar** un volumen (`fsck`): cadenas que dan vueltas o terminan en clústeres libres, tamaños incorrectos, clústeres compartidos, carpetas que no se pueden leer y clústeres que no son de nadie, que se guardan como archivos en `lost_found` y no se tiran. Cada reparación se pregunta antes.
- **Buscar archivos borrados** (`recover`), decir lo seguro que está de cada uno y copiar fuera lo que se puede leer. Nunca escribe en el disco.
- **Sacar archivos de un volumen dañado** con `get`, incluso saltando las partes que no se pueden leer.

La ventana tiene las seis primeras. [La línea de comandos](docs/es/CLI.md) las tiene todas.

## Documentación

| | |
|---|---|
| [docs/es/GUI.md](docs/es/GUI.md) | la ventana: qué hace cada botón, con el comando al que corresponde |
| [docs/es/CLI.md](docs/es/CLI.md) | la línea de comandos: cada comando y opción explicados, recetas y los archivos que crea |
| [docs/es/COMPILAR.md](docs/es/COMPILAR.md) | qué necesitas, cómo compilar, instalar, usar sin root en Linux, comprobar tu compilación y qué hacer cuando algo falla |
| [docs/es/GITHUB.md](docs/es/GITHUB.md) | cómo publicar esto como fork, subir cambios, activar Actions y mantenerlo sincronizado con el proyecto original |
| [docs/es/COMPARATIVA.md](docs/es/COMPARATIVA.md) | comparativa entre FATX (SourceForge), el freeXplorer-rs original y esta versión |
| [docs/COMPARISON.md](docs/COMPARISON.md) | la misma comparativa en inglés |
| `man freexplorer-rs`, `man freexplorer-rs-gui` | lo mismo como páginas de manual ([man/](man/), en español en [man/es/](man/es/)) |
| [fuzz/README.es.md](fuzz/README.es.md) | los objetivos de fuzzing |
| [PHYSICAL_DISK_TEST_PLAN.es.md](PHYSICAL_DISK_TEST_PLAN.es.md) | un orden prudente para probar el programa con un disco real |
| [PHYSICAL_DISK_TEST_PLAN.md](PHYSICAL_DISK_TEST_PLAN.md) | el plan de pruebas físicas en inglés |
| [CHANGES_REVIEW.es.md](CHANGES_REVIEW.es.md) | qué cambió en esta revisión y qué falta |
| [CHANGES_REVIEW.md](CHANGES_REVIEW.md) | el registro de cambios en inglés |

## Dónde está

Todavía en construcción. Las pruebas anteriores del proyecto indican que se usaron la ventana y la línea de comandos en Windows, y que Linux se probó en Ubuntu bajo WSL2. macOS no se ha ejecutado. Los resultados de Windows son antecedentes documentados, no una nueva prueba de ejecución de esta revisión: el nuevo trabajo de Actions en Windows compila el workspace, pero no inicia la GUI ni monta un disco físico.

| | Windows | Linux | macOS |
|---|---|---|---|
| Archivos de imagen (navegar, copiar, formatear, copia de seguridad) | sí | sí | escrito, sin ejecutar |
| Discos reales | sí | sí | escrito, sin ejecutar |
| Montar como carpeta o unidad | sí, con WinFsp | sí, con FUSE | escrito, sin ejecutar |
| Ventana | sí | sí | escrito, sin ejecutar |

En Linux formateé, escribí, hice copia de seguridad y restauré un disco virtual por su dispositivo de bloques, lo monté con FUSE e hice lo mismo desde la ventana. Los volúmenes escritos allí se leen y comprueban limpios también en Windows. También se usó un disco Xbox real bajo Linux: se escribieron archivos por el dispositivo en bruto y por un montaje FUSE de lectura y escritura (copiar, renombrar, borrar), se releyeron y comprobaron, y se quitaron de nuevo. Restaurar una copia de seguridad todavía no se ha ejecutado en Linux.

El botón Install driver se probó en Ubuntu, donde instaló FUSE 3 con apt. Los comandos de dnf, pacman y zypper y la página de descarga de macOS están escritos pero no se han ejecutado.

«Escrito, sin ejecutar» significa que compila para ese sistema y que la parte que lee la salida de `diskutil` de macOS está probada con muestras guardadas, pero no he podido ejecutar nada en un Mac todavía. Trátalo como no probado hasta que eso cambie.


**GitHub Actions.** El repositorio incluye comprobaciones automáticas de formato, análisis y pruebas en Linux; comprobaciones de compilación nativa ARM64 para Linux y Windows; comprobaciones de compilación en macOS; fuzzing programado; y un workflow de publicación. Al subir una etiqueta de versión como `v1.0.0-rc.1`, se generan paquetes descargables de la CLI y la GUI para Linux x86_64 y ARM64, Windows x86_64 y ARM64, y macOS (Intel x86_64 y Apple Silicon arm64); los seis archivos y sus sumas SHA-256 se adjuntan a una Release de GitHub. Ambas compilaciones de Linux usan Ubuntu 24.04 (glibc 2.39); por tanto, los binarios podrían no ejecutarse en distribuciones con una versión de glibc más antigua. Los binarios de macOS no están firmados ni notarizados; los de Windows no tienen firma Authenticode. Estas compilaciones no prueban discos físicos ni garantizan el montaje en tiempo de ejecución en todos los sistemas operativos o arquitecturas. Consulta [docs/es/COMPILAR.md](docs/es/COMPILAR.md#github-actions).

**Probado sin hardware real.** Las pruebas automáticas (más de quinientas, ejecutadas en Linux) usan archivos de imagen y unidades simuladas, incluidas unas que fallan al leer, que pierden la corriente a mitad de una escritura y que solo aceptan accesos de sectores de 4096 bytes. `fsck --fix` se ejecuta contra miles de volúmenes dañados al azar, y los lectores de lo que viene de un disco, de un archivo de cambios o del archivo de preferencias se someten a fuzzing. Nada de eso sustituye probarlo con un disco real: [PHYSICAL_DISK_TEST_PLAN.es.md](PHYSICAL_DISK_TEST_PLAN.es.md) lista lo que falta por probar.

## Ojo

freeXplorer-rs escribe en discos. Formatear y restaurar una copia de seguridad borran todo lo que haya en el destino, así que comprueba el número de disco y guarda una copia de lo que te importe. Leer, montar y escribir archivos (desde la línea de comandos y por un montaje de lectura y escritura, incluido renombrar y borrar, en Windows y en Linux) se probó con un disco real y quedó limpio al comprobarlo después. Hacer copias de seguridad, formatear y restaurar solo se han ejecutado con archivos de imagen y discos virtuales por ahora, y todavía no he probado en una consola un disco hecho con él.

El programa se niega a escribir en el disco desde el que arranca el ordenador y en cualquier disco que tenga letras de unidad, salvo que pases `--allow-pc-disk`. Las operaciones de archivos que escriben y los montajes de lectura y escritura ejecutan primero una comprobación del sistema de archivos y rechazan los volúmenes con errores estructurales; sacar archivos (`get`, `recover`, `backup`, montajes de solo lectura) sigue funcionando con ellos. Para arreglar un volumen así está `fsck --fix`, que pregunta antes de cada reparación. Cambia el volumen, así que pruébalo primero con `--diff ARCHIVO` o haz una copia del disco, y lee qué significa sacar una carpeta del árbol en la parte de `fsck` de [docs/es/CLI.md](docs/es/CLI.md). Esto es una protección y una herramienta de reparación, no una garantía contra una avería de hardware: haz copia del disco antes de escribir en él y usa `--diff ARCHIVO` para ensayar los cambios sin escribir en el disco físico.

## Inicio rápido

Con la ventana: ejecuta `freexplorer-rs-gui`, elige un disco a la izquierda, elige una partición y pulsa **Mount**. Aparece como una unidad o una carpeta, de solo lectura salvo que marques *Allow writing when mounting*.

Con la línea de comandos (`list` muestra los nombres de los discos; usa `sudo` en Linux y macOS y un símbolo con permisos de administrador en Windows para los discos reales, o trabaja con un archivo de imagen, que no necesita permisos):

```
freexplorer-rs list
freexplorer-rs info disk:sdb
freexplorer-rs ls disk:sdb content '\Content' -l
freexplorer-rs get disk:sdb content '\Content\0000000000000000' ~/copia
freexplorer-rs put practica.img content ~/juegos/MiJuego '\Content\0000000000000000\4D5307E6' --verify
freexplorer-rs fsck practica.img content
freexplorer-rs recover practica.img content --extract ~/recuperado
freexplorer-rs backup disk:sdb ~/xbox.img --tolerate-read-errors
```

Para practicar sin arriesgar nada: `freexplorer-rs new-image practica.img --size 8G` y luego `format practica.img --all`. Y para ensayar una escritura en un disco real, añade `--diff prueba.fxdiff` al comando y mira [Probar las cosas antes](docs/es/CLI.md#probar-las-cosas-antes).

## Qué necesitas

- **Windows 10 u 11, x64**, o **Windows 11 ARM64** para la compilación ARM64 nativa; todavía falta probar su ejecución en hardware ARM64 real. Necesitas un controlador gráfico con OpenGL 2, el [Microsoft Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) correspondiente a la arquitectura del programa (x64 o ARM64; la mayoría de los PC ya tienen el runtime x64), y [WinFsp](https://winfsp.dev) solo para montar (`winget install WinFsp.WinFsp`, o el botón Install driver). WinFsp también admite Windows ARM64 nativo, además de x64. Si la compilación x64 indica que falta `VCRUNTIME140.dll`, instala `winget install Microsoft.VCRedist.2015+.x64`.
- **Permisos de administrador** para abrir un disco real. La ventana los pide al arrancar en Windows. En Linux y macOS arráncala con sudo, o en Linux da acceso a tu usuario a un disco con una regla de udev ([cómo](docs/es/COMPILAR.md#usarlo-sin-root-linux)).
- **Linux:** FUSE 3 (`sudo apt install fuse3`) para montar; el botón Install driver lo instala con apt, dnf, pacman o zypper. Para la ventana, OpenGL y las bibliotecas habituales de escritorio, que cualquier escritorio tiene. Los botones Browse usan `xdg-desktop-portal`; sin él, escribe la ruta.
- **macOS:** [macFUSE](https://macfuse.github.io), que necesita tu aprobación en Ajustes del Sistema y un reinicio, así que el botón Install driver solo puede abrir su página de descarga.

Para compilarlo tú mismo necesitas [Rust](https://rustup.rs) 1.95 o más reciente: mira [docs/es/COMPILAR.md](docs/es/COMPILAR.md).

## Fuentes

- Free60 wiki, [FATX](https://free60.org/System-Software/Systems/FATX/) y [el disco duro de la Xbox 360](https://free60.org/Hardware/Console/HDD/), para la estructura del sistema de archivos y los desplazamientos de las particiones
- [patatetom/xtaf](https://github.com/patatetom/xtaf), cuya salida de ejemplo de un disco real sirvió para comprobar los cálculos de tamaño
- [Coding FATX support for 2.6](https://lkml.iu.edu/hypermail/linux/kernel/0709.2/3089.html) en la lista de correo del kernel de Linux, para la forma general del formato
- La documentación y las cabeceras de [WinFsp](https://winfsp.dev)
- La forma en que `recover` adivina los clústeres de un archivo borrado sigue lo que hace la herramienta `fatx` (SourceForge), sin usar su código

## Sin relación

freeXplorer-rs no tiene nada que ver con FATXplorer ni con su autor, ni con Microsoft. Xbox y Xbox 360 son marcas registradas de Microsoft.

## Licencia

GPL 3.0, mira [LICENSE](LICENSE). Es GPL porque los enlaces de Rust a WinFsp que usa lo son.

El montaje funciona gracias a WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos, https://github.com/winfsp/winfsp, mira [THIRD-PARTY.txt](THIRD-PARTY.txt).
