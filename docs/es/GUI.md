# La ventana

[English](../GUI.md) · **Español**

`freexplorer-rs-gui` es el mismo programa con botones. El modo claro u oscuro es el interruptor de arriba a la derecha, y la
ventana lo recuerda, igual que lo elegido en *Mount options*, para la próxima vez. *Allow writing when mounting* no se
recuerda: siempre empieza desactivado. Todo lo que hace la ventana lo hace el mismo código que la
[línea de comandos](CLI.md), así que las dos siempre coinciden. Los textos de la ventana están en inglés, y aquí se
conservan tal como aparecen.

![La ventana en modo claro](../../screenshots/light.png)

## Cómo arrancarla

```
freexplorer-rs-gui [archivo-de-copia ...] [--no-elevate]
```

Abrir un disco real necesita permisos de administrador. En Windows la ventana los pide una vez, al arrancar
(`--no-elevate` lo evita, solo para mirar archivos de imagen); en Linux y macOS arráncala con `sudo`, o en Linux da acceso
a tu usuario al disco con una regla de udev (mira [COMPILAR.md](COMPILAR.md#usarlo-sin-root-linux)). Cualquier archivo que
pongas en la línea de comandos se abre como si lo hubieras cargado con *Load backup...*.

Los ajustes (modo oscuro y lo elegido en *Mount options*) se guardan en `settings.json`, en una carpeta llamada
`freeXplorer-rs` dentro de `%APPDATA%` en Windows, `~/Library/Application Support` en macOS, y `$XDG_CONFIG_HOME` (o
`~/.config`) en Linux. Borrar el archivo lo deja todo como al principio.

## Cómo está organizada

- **A la izquierda, Drives.** Cada disco del ordenador, y las copias de seguridad y memorias USB que añadas. Haz clic en uno
  para seleccionarlo.
- **A la derecha, las particiones.** Las particiones del disco seleccionado: nombre, tamaño, formato, desplazamiento y estado
  (montada, necesita formato, no es FATX...). La fila de una partición montada se pone verde.
- **Abajo,** el progreso de lo que se está haciendo, con *Stop* donde se puede parar, y los mensajes.
- **Arriba a la derecha,** el interruptor *Dark mode* y el botón del **controlador**. Su punto es verde y dice *Driver
  installed* cuando el controlador que necesita el montaje (WinFsp, FUSE 3, macFUSE) está instalado, ámbar cuando dice
  *Installing driver...* o *Restart needed*, y rojo cuando dice *Install driver*. Púlsalo cuando esté en rojo para
  instalarlo (en Linux con apt, dnf, pacman o zypper; en macOS abre la página de descarga de macFUSE), o púlsalo en otro
  caso para leer los detalles. Si pasas el cursor por encima, muestra los mismos detalles.

Los discos que podrían hacerte daño (el disco desde el que arranca el ordenador, o cualquiera con letras de unidad o sistemas de
archivos montados) no se pueden escribir desde la ventana.

## Los botones

### Primera fila

| botón | qué hace | línea de comandos |
|---|---|---|
| **Load backup...** | añade un archivo de copia de seguridad (o cualquier imagen) a la lista de discos, para mirar dentro. También puedes arrancar el programa con el nombre del archivo | una imagen como destino |
| **Load USB drive...** | añade una memoria USB que preparó una consola: elige la carpeta donde está montada, la que tiene la carpeta `Xbox360` | la carpeta como destino |
| **Create backup...** | guarda el disco seleccionado entero en un archivo, con un `.sha256` al lado. Opciones: releerlo después y comparar (más lento), y *Keep going past parts of the drive that can't be read* (las guarda como ceros, escribe un `.bad-sectors.txt` y marca la copia como incompleta) | `backup` |
| **Restore backup...** | escribe una copia de seguridad en otro disco para dejarlo como un clon exacto. Borra el destino: antes tienes que escribir su nombre. Una copia incompleta lo avisa y necesita marcar *Restore it anyway, I accept that parts of it are missing*. *Keep this drive's own security sector* deja los primeros 512 KB del destino como están | `restore` |
| **Refresh** | vuelve a buscar discos (después de conectar uno) | `list` |

### Segunda fila

| botón | qué hace | línea de comandos |
|---|---|---|
| **Mount** | muestra la partición seleccionada como una unidad nueva en Este equipo (Windows) o como una carpeta (Linux, macOS). De solo lectura salvo que *Allow writing when mounting* esté marcado | `mount` |
| **Unmount** | la desmonta. Hazlo antes de desconectar el disco. Si otra cosa la desmonta (`fusermount3 -u`, `umount`), la fila lo nota en un segundo y guarda lo que quedaba por escribir (Linux y macOS) | |
| **Open in Explorer** / **Open folder** | abre la partición montada en el explorador de archivos | |
| **Allow writing when mounting** | márcalo para poder escribir en el montaje. Desactivado cada vez que arranca el programa | `--rw` |
| **Mount options...** | mira más abajo | `--diff`, `--cutname`, `--folder`, `--uid`, `--gid`, `--mask` |
| **Try-out changes...** | aparece mientras el modo de prueba está activado: revisar, aplicar o descartar los cambios. Mira más abajo | `diff list`, `diff apply`, `diff discard` |
| **Check** | busca daños en la partición seleccionada (solo lectura). También mira dentro del archivo de cambios mientras el modo de prueba está activado | `fsck` (sin `--fix`) |
| **Label...** | muestra la etiqueta del volumen y la cambia (15 caracteres como máximo; vacía la quita). Necesita la partición desmontada | `label` |
| **Format...** | borra particiones. Mira más abajo | `format` |

Reparar un volumen dañado (`fsck --fix`), buscar archivos borrados (`recover`) y copiar archivos con un comando (`get`,
`put`) son, por ahora, solo de la línea de comandos. Con una partición montada, se copia con el explorador de archivos.

## Mount options

*Mount options...* guarda lo que se aplica la próxima vez que pulses Mount (lo mismo que las opciones de la línea de
comandos con el mismo nombre).

- **Where to mount it** (Linux y macOS): una carpeta escrita o elegida con *Browse...*, como `/mnt/xbox`. Vacía deja el sitio
  de siempre, una carpeta con el nombre de la partición dentro de `freeXplorer-rs` en tu carpeta personal. Justo debajo del
  campo la ventana dice si la carpeta se puede usar: tiene que ser una carpeta, vacía, sin nada montado encima, y o tuya o
  una que el programa pueda crear (una carpeta que no existe se crea al montar y se quita al desmontar). Cuando no se puede
  usar, dice por qué y qué hacer, por ejemplo `sudo mkdir -p /mnt/xbox && sudo chown $USER /mnt/xbox` para una carpeta en
  `/mnt`, o arrancar el programa con sudo. También lo dice cuando el usuario no tiene permiso para usar FUSE (`/dev/fuse`
  cerrado para todos menos root).
- **Try-out mode: keep the changes in a separate file and leave the drive alone.** Con *Allow writing* marcado puedes copiar,
  borrar y renombrar en el explorador de archivos sobre un disco real sin riesgo. Mientras está activo, junto al botón se
  muestra una pequeña nota *Try-out*. Elige dónde guardar los cambios (`.fxdiff`); un archivo que ya existe se vuelve a usar,
  con sus cambios dentro, y solo sirve para el disco para el que se hizo (el mismo disco por otro puerto o adaptador, con
  sectores de 512 o de 4096 bytes, sigue sirviendo).
- **Shorten names longer than 42 characters**, para que el explorador de archivos pueda guardarlos: se convierten en el
  principio del nombre, una `~` y un código corto.
- **Who the files belong to** (Linux y macOS): propietario y grupo como números, y una máscara de permisos. Cuando se arranca
  con sudo, el propietario y el grupo empiezan siendo los de la persona que ejecutó sudo.

## Try-out changes

Mientras el modo de prueba está activado, *Try-out changes...* abre lo que se puede hacer con el archivo una vez que las
particiones del disco están desmontadas:

- **Review changes** lista los archivos y carpetas que se añadieron, cambiaron o quitaron, comparados con el disco. No cambia
  nada. Lee todos los archivos, así que un disco grande tarda, y se puede parar.
- **Apply to the drive...** hace una copia de seguridad de todo el disco y la comprueba, escribe los cambios en el disco y
  vuelve a comprobarlo. Un disco real necesita que escribas su nombre; un archivo de copia, una marca. Guarda la copia de
  seguridad en otro disco físico. Si se interrumpe, aplica otra vez con el mismo archivo: sigue desde donde se quedó. Una vez
  que empieza a escribir no se puede parar, porque un disco a medio escribir es peor que uno terminado.
- **Discard changes...** borra el archivo de cambios. El disco no se toca, solo pierdes los cambios.

## Format

*Format...* borra particiones, y antes tienes que escribir el nombre del disco.

- **Format the drive** borra las particiones que marques: Content y la partición de compatibilidad con Xbox 1, más las
  particiones del sistema si el disco no las tiene. *Limit Content to (GB)* deja el resto sin usar, y se puede elegir el
  tamaño de clúster.
- **Only the Xbox 1 Compatibility partition** la crea si el disco no la tiene, o la borra y la vuelve a crear. No se toca
  nada más. Hay una casilla para formatearla al estilo de la Xbox original (little endian).

No sirve para memorias USB: esas se formatean con la consola.

## Qué discos aparecen

Los discos del ordenador, las copias de seguridad y memorias USB que cargaste, y las unidades de memoria y discos de kit de
desarrollo que se reconocen. Un disco que se direcciona con sectores de 4096 bytes aparece con una nota (normalmente es el
modo 4K del adaptador); funciona igual.
