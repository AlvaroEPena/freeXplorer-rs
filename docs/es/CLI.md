# Referencia de la línea de comandos

[English](../CLI.md) · **Español**

`freexplorer-rs` es el programa de línea de comandos. Todo lo que hace también está en [la ventana](GUI.md), salvo lo que
se marca más abajo como *solo línea de comandos*. `freexplorer-rs help` muestra una versión corta de esta página, y
`man freexplorer-rs` tiene lo mismo en forma de manual.

- [Lo básico](#lo-básico): destinos, particiones, rutas, seguridad, código de salida
- [Mirar](#mirar): `list`, `info`, `ls`, `fsck`, `recover`, `label`
- [Mover archivos](#mover-archivos): `get`, `put`, `mkdir`, `rm`, `mv`
- [Formatear](#formatear): `format`, `new-image`
- [Copias de seguridad](#copias-de-seguridad): `backup`, `restore`
- [Probar las cosas antes](#probar-las-cosas-antes): `--diff`, `diff list`, `diff apply`, `diff discard`
- [Montar](#montar): `mount`
- [Opciones de todos los comandos](#opciones-de-todos-los-comandos)
- [Recetas](#recetas)
- [Archivos que crea el programa](#archivos-que-crea-el-programa)

## Lo básico

### Destinos

Casi todos los comandos empiezan con un *destino* (*target*), que es uno de estos:

| destino | qué es | ejemplo |
|---|---|---|
| `disk:N` | un disco físico. En Windows `disk:3`, en Linux `disk:sdb`, en macOS `disk:disk2`. `list` los muestra. | `disk:sdb` |
| un archivo | una imagen en bruto de un disco o de una partición, como las que hacen `backup` y `new-image` | `practica.img` |
| una carpeta | una memoria USB que preparó una consola: la carpeta donde está montada (o su carpeta `Xbox360`) | `/run/media/tu/MEMORIA`, `E:\` |

Los discos físicos necesitan un símbolo con permisos de administrador o `sudo` (en Linux se puede dar acceso a un solo disco a
un grupo, mira [COMPILAR.md](COMPILAR.md#usarlo-sin-root-linux)). Los archivos de imagen no necesitan permisos especiales,
así que son el sitio donde practicar.

**Memorias USB.** Una consola no convierte una memoria USB en un disco propio. Guarda lo que sería un disco duro en archivos
llamados `Data0000`, `Data0001` y así, dentro de una carpeta llamada `Xbox360`, y deja el resto de la memoria como está. Da
como destino la carpeta donde está montada la memoria, o su carpeta `Xbox360`, y los archivos se leen y escriben como un solo
disco. `Data0000` dice cuánto ocupan los datos de los archivos que vienen después de los dos primeros, y los archivos tienen
que sumar exactamente eso, o no se abre nada. A una memoria se le puede copiar y de ella sacar, comprobarla, montarla y
probarla como cualquier otro destino, pero no se puede formatear ni restaurar una copia de seguridad sobre ella, porque
quedaría organizada como un disco duro y se escribiría encima del principio de los archivos. Formatea la memoria con la consola. Una
memoria que no muestra sus particiones se puede mirar con `info --find-volumes`.

**Unidades de memoria y discos de kit de desarrollo** también se reconocen. Una unidad de memoria muestra las particiones
`syscache` y `content`, un disco de kit de desarrollo `dashboard` (`xdv`) y `content`. Dónde está cada una se tomó de lo que
hace `fatx`, y nada de eso se ha probado con una unidad de memoria ni un disco de kit reales. Se pueden navegar, copiar a ellas
y de ellas, comprobar y montar, pero `format` organiza un disco como el disco duro de una consola comercial, así que no lo
uses en ellos.

**Sectores.** Un disco de consola normalmente se direcciona en sectores de 512 bytes. `list` e `info` dicen cómo direcciona el
sistema cada disco. `4096 B sectors` suele ser el modo 4K de un adaptador USB, y `512 B sectors, 4096 B physical` es un disco
512e (el disco de portátil de siempre, nada de lo que preocuparse). El programa trabaja en bytes, así que el contenido es el
mismo de una forma y de otra, y el mismo disco visto con uno u otro tipo de adaptador es también el mismo disco para un archivo
de cambios. `put`, `get` (incluido `--tolerate-read-errors`), `mkdir`, `mv`, `rm`, `label`, `fsck`, `format`, `backup` y
`restore` se prueban a través de la propia línea de comandos contra una unidad simulada que solo acepta sectores completos de
4096 bytes.

### Particiones

Un disco duro de consola tiene estas: `content` (juegos y partidas, la grande), `compat` (compatibilidad con Xbox 1), `sysext`
y `sysext2`. `syscache` y `gamecache` también aparecen en la lista, pero en un disco duro no son FATX (son el formato de caché
propio de la consola), así que no se pueden navegar. Una unidad de memoria muestra `syscache` y `content`, y un disco de kit de
desarrollo `dashboard` y `content`. También valen los nombres cortos de `fatx`: `x2` (content), `x1` (compat), `se1`, `se2`,
`sc`, `gc` y `xdv` (dashboard). Una imagen de una sola partición se llama `partition`. Los comandos que reciben una partición la
reciben justo después del destino. Se puede omitir cuando el disco solo tiene una partición FATX que abrir, y si no el comando
lista las que se pueden elegir.

### Rutas

Las rutas dentro del disco usan barras invertidas, empezando por la raíz de la partición: `\Content\0000000000000000`. En un
terminal de Linux o macOS ponlas entre comillas (`'\Games'`) o duplica la barra (`\\Games`), o el terminal se la come. Los
nombres no distinguen mayúsculas (FATX las ignora), tienen como mucho 42 caracteres y solo usan los caracteres que FATX permite.
`--cutname` acorta los nombres más largos en vez de rechazarlos, y `put --dry-run` dice de antemano cuáles se rechazarían.

### Seguridad

- Todo es de **solo lectura** salvo que el comando cambie cosas. Los montajes son de solo lectura salvo que pases `--rw`.
- Todo lo que borra un disco te pide que escribas su nombre (`disk 3`), o que pases `--confirm "disk 3"` en un guion.
- El programa se niega a escribir en el disco desde el que arranca el ordenador y en cualquier disco con letras de unidad o
  sistemas de archivos montados, salvo que pases `--allow-pc-disk`.
- Los comandos que escriben en un volumen y los montajes de lectura y escritura hacen antes una comprobación y **rechazan un
  volumen con errores estructurales**. Usa `fsck --fix` (mejor con `--diff`, mira más abajo) para arreglarlo antes.
- `--diff ARCHIVO` convierte cualquier comando en un ensayo: no se escribe en el disco y los cambios van a un archivo que
  puedes revisar, aplicar o tirar.
- Sacar datos **de** un volumen dañado siempre está permitido: `get`, `ls`, `recover`, `backup` y los montajes de solo lectura
  no se niegan.

### Código de salida

`0` éxito, `1` el comando no se pudo hacer (o terminó con algo que falló o con un aviso, como `get` saltando una carpeta
dañada o rellenando con ceros partes ilegibles), `2` el comando se usó mal, `130` cancelado con Ctrl+C.

## Mirar

### `list [--scan]`

Muestra los discos conectados a este ordenador y cómo se direcciona cada uno (`512 B sectors`, o `512 B sectors, 4096 B
physical` para un disco 512e), con una nota cuando no son los sectores de 512 bytes que normalmente muestra un disco de consola.
`--scan` además mira dentro de cada disco para decir cuáles tienen un disco de Xbox 360; eso solo funciona como root o
administrador, y un disco con sistemas de archivos montados aparece como `[has file systems mounted]` y no se abre.

### `info <destino> [--usage] [--find-volumes]`

Muestra las particiones de un disco o imagen: nombre, tamaño, desplazamiento, formato y, para un disco, cómo se direcciona.
`--usage` añade cuánto se usa de cada partición. `--find-volumes` lee todo el disco y dice dónde está cada volumen XTAF o FATX,
para un disco que no se reconoce (y es la forma de mirar una memoria USB que no muestra nada).

### `ls <destino> [partición] [ruta] [-l]`

Lista una carpeta (la raíz por defecto). `-l` añade los atributos, el tamaño y la fecha de cada entrada.

### `fsck <destino> [partición] [--fix [--auto | --yes | --no]]`

Comprueba si una partición tiene daños y dice lo que encontró. Sin `--fix` solo mira.

Con `--fix` pregunta cada reparación, una a una, y no cambia nada a lo que no se haya dicho que sí:

| encuentra | ofrece |
|---|---|
| una cadena que da vueltas, sale del volumen o termina en un clúster libre o malo | cortar la cadena después del último clúster que está bien; si ninguno lo está, dejar un archivo vacío (o quitar la entrada de una carpeta) |
| un archivo cuyo tamaño es mayor que lo que contiene su cadena | poner su tamaño a lo que contiene la cadena |
| una cadena más larga de lo que necesita su tamaño | liberar los clústeres del final (`[y/N]`), o dejar el archivo tan grande como la cadena |
| clústeres compartidos por dos archivos | darle a uno una copia propia, o cortar su cadena antes de ellos, o quitar su entrada |
| una carpeta o archivo cuya entrada no tiene clúster | quitar la entrada, o dejarla como un archivo vacío |
| una carpeta que no se puede leer porque algunas entradas tienen una longitud de nombre que ninguna entrada puede tener | **marcar esas entradas como borradas**: la carpeta vuelve a leerse y lo que apuntaban va a `lost_found` |
| la misma carpeta, con más de 4096 entradas, que son las que lee una consola | terminarla después de las 4096 primeras (`[y/N]`) |
| una carpeta ilegible, cuando se han rechazado las ofertas anteriores | **sacar la carpeta** del árbol (`[y/N]`), mira más abajo |
| clústeres que no son de nadie | mover cada cadena a `lost_found` como un archivo llamado `FILE000`, `FILE001`..., o liberarlos (`[y/N]`) |

Cada pregunta tiene una respuesta que no pierde nada, que es la que se ofrece (`[Y/n]`). Todo lo que podría perder algo es
`[y/N]`: liberar clústeres, terminar una carpeta en 4096 entradas, sacar una carpeta.

- `--auto` responde solo con las que no pierden nada y deja el resto.
- `--yes` responde que sí a todas las preguntas, salvo que **nunca libera clústeres que no son de nadie** y nunca saca una
  carpeta (eso solo se ofrece cuando rechazaste marcar las entradas).
- `--no` responde que no a todo, que es una forma de ver qué se preguntaría.

**Sacar una carpeta** pierde los nombres que había dentro y nada más. Los clústeres de la propia carpeta y todo lo que
había en ella (también las subcarpetas) se mueven a `lost_found` como archivos, y `lost_found\README.txt` dice qué carpeta
era, por qué, y qué `FILE` guarda sus entradas tal como estaban. La nota se amplía si ya hay una de una reparación anterior.
La raíz no se puede sacar: solo se le aplican las dos primeras ofertas.

Los clústeres que no son de nadie solo se miran cuando ya no quedan errores, porque una carpeta que no se puede leer puede
estar escondiendo los archivos que son sus dueños. El nombre `lost_found` no lleva el `+` que usa `fatx`, porque la consola
no lo acepta en un nombre.

Una reparación cambia el volumen. Pruébala antes con `--diff ARCHIVO`, o haz una copia del disco.

### `recover <destino> [partición] [--extract CARPETA] [--path TEXTO] [--only-intact] [--all] [--no-leaked-chains]`

Busca archivos y carpetas que se borraron y dice lo seguro que está de cada uno. **Nunca escribe en el disco.**

Borrar algo solo cambia el primer byte de su entrada, así que su nombre, tamaño y fecha siguen ahí, pero la lista de clústeres
en que estaba no: el sistema de archivos la libera. Entonces los clústeres se adivinan, como lo hace `fatx`: desde el primer
clúster se van tomando los libres uno tras otro hasta que hay los suficientes para el tamaño. Cada archivo se adivina por
separado, y luego se comparan las suposiciones:

- **intact** (intacto): sus clústeres estaban libres y seguidos. Si se escribió así y nada lo sobrescribió, está como estaba.
- **scattered** (disperso): hubo que saltar clústeres en uso (o se incorporó una cadena de clústeres perdidos), así que pudo
  estar en trozos o estar parcialmente sobrescrito.
- **contested** (disputado): la suposición de otro archivo borrado tiene algunos de los mismos clústeres, y nada dice cuál de
  los dos es. A diferencia de `fatx`, un clúster que dos archivos borrados quieren no se le quita a uno para dárselo al otro,
  porque eso puede quitárselo a un archivo que nunca se tocó: los dos se quedan con su suposición, y cada uno dice con qué
  otro archivo compite y cuál es más nuevo.
- **lost** (perdido): su primer clúster vuelve a estar en uso o no hay suficientes clústeres libres.

`--extract CARPETA` copia a este ordenador lo que se puede leer, con las carpetas en que estaba, y un `recovery-report.txt` que
dice lo que vale cada uno; un nombre que ya existe recibe otro. `--path TEXTO` se queda con lo que tenga el texto en su ruta,
`--only-intact` deja fuera el resto, `--all` lista también lo perdido, y `--no-leaked-chains` no incorpora cadenas de clústeres
que no son de nadie. Todavía no hay forma de devolver un archivo a su sitio. Un archivo cuya entrada se reutilizó para otro
no deja nada que encontrar, y una suposición es solo una suposición: mira lo que sea disperso o disputado antes de fiarte. Un
volumen donde una carpeta vuelve a otra de más arriba se recorre sin dar vueltas.

### `label <destino> [partición] [NOMBRE | --clear]`

Muestra la etiqueta del volumen, o la cambia (15 caracteres como máximo) o la quita (`--clear`). La etiqueta es lo que la
consola y el administrador de archivos muestran para la partición.

## Mover archivos

### `get <destino> [partición] <ruta> <destino-en-el-PC> [--force] [--quiet] [--tolerate-read-errors [--max-unreadable TAMAÑO]]`

Copia un archivo o una carpeta del disco a este ordenador. `--force` reemplaza lo que ya está (sin ello, un nombre que ya
existe se salta y cuenta como un fallo), `--quiet` imprime menos.

`--tolerate-read-errors` es para un disco que falla: la parte de un archivo que no se puede leer se sustituye por ceros y se
lista en un informe `.bad-sectors.txt` junto a la copia (los sectores que van seguidos son una sola entrada), y el comando
termina con un estado de aviso. Cuando una lectura falla, se vuelve a intentar en trozos tan grandes como un sector del disco
(512 bytes, o 4096 en un disco que muestra sectores de 4096 bytes), así que un sector malo se pide una vez y no ocho, que en un
disco que falla es la diferencia entre una espera y otra mucho más larga. Se detiene, conservando lo copiado, cuando
`--max-unreadable` (64M si no se indica) seguidos no se pueden leer, que casi siempre es un cable que se soltó o un disco que
dejó de responder. Esto solo cubre el contenido de los archivos: una carpeta o la tabla de archivos que no se pueda leer termina
la copia.

Una carpeta cuya entrada apunta a otra que ya se copió (un daño que `fsck` informa como un clúster que «loops back») se salta
y se informa, y el comando termina con un estado de fallo. No da vueltas y vueltas.

### `put <destino> [partición] <origen> <ruta> [--force] [--quiet] [--verify] [--dry-run]`

Copia un archivo o una carpeta al disco. Si `ruta` es una carpeta que existe, el origen va dentro; si no, `ruta` es el nombre
nuevo.

- `--dry-run` no escribe nada y dice qué nombres rechazaría o acortaría FATX, y qué carpetas chocarían porque FATX ignora las
  mayúsculas.
- `--verify` hace permanente lo escrito, le pide al sistema que olvide lo que recuerda del disco (Linux, y discos en bruto de
  macOS; donde no puede, lo dice y la relectura puede venir de la memoria), relee cada archivo copiado y compara el SHA-256 con
  el del origen. Al final abre el volumen de nuevo desde cero y lo comprueba, así que también se detecta una FAT o una carpeta
  dañadas. Una diferencia es un fallo, y el archivo copiado no se deshace.

Los enlaces simbólicos del PC no se siguen: cada uno se salta y cuenta como un fallo.

### `mkdir <destino> [partición] <ruta>`, `rm <destino> [partición] <ruta> [-r]`, `mv <destino> [partición] <de> <a>`

Crean una carpeta, quitan un archivo o carpeta (`-r` para una carpeta con cosas dentro), mueven o renombran. `rm -r` mira todo
lo que borraría antes de borrar nada, y se niega (sin borrar nada) si una carpeta vuelve a otra de más arriba.

## Formatear

### `format <destino> (--all | --partitions a,b | --whole) [--label NOMBRE] [--cluster-size 16K] [--content-size 100G] [--dry-run] [--yes] [--confirm "disk 3"]`

**Borra.** Organiza un disco como el de una consola y crea los sistemas de archivos.

- `--all` formatea todas las particiones de una estructura de consola (las particiones del sistema se crean si el disco no las
  tiene).
- `--partitions content,compat` formatea solo esas (`--partitions compat` es la forma de rehacer solo la partición de
  compatibilidad con Xbox 1).
- `--whole` crea un volumen que ocupa toda la imagen; solo para archivos de imagen.
- `--cluster-size` (16K por defecto), `--content-size` limita la partición de contenido (el resto del disco queda sin usar),
  `--label` le pone nombre, `--dry-run` muestra lo que se escribiría y no escribe nada.
- Lista lo que se va a borrar y pide confirmación: un disco necesita que escribas su nombre (`disk 3`) o `--confirm "disk 3"`,
  y una imagen necesita que escribas `yes` o `--yes`. Sin ninguna de las dos cosas, no se cambia nada.

No sirve para memorias USB (formatéalas con la consola), unidades de memoria ni discos de kit de desarrollo.

### `new-image <archivo> --size 8G [--partition] [--label NOMBRE] [--cluster-size 16K]`

Crea una imagen vacía para practicar: un disco entero organizado como el de una consola (de al menos 5 GB, aunque el archivo
solo ocupa el espacio de lo que se escribe), o con `--partition` una sola partición de cualquier tamaño. No acepta las opciones
de los demás comandos.

## Copias de seguridad

Una copia de seguridad es una copia en bruto de cada sector, el tipo de imagen que hace `dd`, de todo el disco, con todas sus
particiones, con un archivo `.sha256` al lado que se comprueba antes de restaurar. Las partes vacías no se guardan donde el
sistema de archivos lo permite (`--no-sparse` las guarda).

### `backup <destino> <archivo> [--no-verify] [--no-sparse] [--tolerate-read-errors [--max-unreadable TAMAÑO]]`

Salvo con `--no-verify`, el archivo se relee después de pedirle al sistema que olvide lo que recuerda de él, de modo que la
comprobación prueba lo que llegó al disco y no la memoria.

`--tolerate-read-errors` es para un disco viejo o que falla. Funciona en dos pasadas: primero cada parte que se lee bien de una
vez, para que la mayoría sana quede a salvo antes de pedir las partes dañadas, y luego las partes que no se pudieron leer
enteras, sector a sector. Lo que no se puede leer se sustituye por ceros y se lista en un informe `.bad-sectors.txt`, y la copia
se marca como **incompleta**, en el informe y en el `.sha256`, así que borrar el informe no quita la marca. Se rinde y borra lo
que escribió cuando `--max-unreadable` (64M si no se indica, mínimo 512 bytes) seguidos no se pueden leer. Se puede parar en
cualquier momento. Un disco que falla puede tardar segundos por cada sector malo: para un daño así de grande, una herramienta de
recuperación dedicada como `ddrescue` lo hace mejor.

### `restore <archivo> <destino> [--keep-header] [--no-verify] [--allow-incomplete] [--confirm "disk 3"] [--yes]`

**Borra el destino.** Escribe una copia de seguridad en un disco para dejarlo como un clon exacto. La copia se comprueba primero
con su `.sha256`, el destino tiene que ser al menos tan grande como el disco del que salió la copia, y el disco se relee después
salvo con `--no-verify`. Una copia incompleta se rechaza salvo con `--allow-incomplete`, porque el disco que crea carece de los
datos que no se pudieron leer. `--keep-header` deja como está el primer medio megabyte del destino (su sector de seguridad), lo
cual solo sirve para un disco que la consola ve con el mismo tamaño que el original.

## Probar las cosas antes

`--diff ARCHIVO` va en cualquier comando que abra un disco o una imagen (es la forma segura de probar `put`, `rm`, `mv`,
`mkdir`, `label`, `fsck --fix` y `mount --rw` en un disco real). El disco se abre de solo lectura y cada cambio va a `ARCHIVO`,
que se crea la primera vez que se escribe algo. Pásale el mismo `ARCHIVO` a los comandos siguientes para ver los cambios, y
omítelo para ver el disco tal como está.

A qué está atado el archivo: a la longitud exacta del disco y a lo que hay guardado en cinco puntos de él, no a cómo está
conectado ni al tamaño de sector con que se muestra. El mismo disco en otro puerto, por otro adaptador USB (de sectores de 512
o de 4096 bytes) o con otro número de disco sigue sirviendo, y también una imagen que se movió, renombró o copió. El archivo
guarda una nota del disco y de cómo estaba conectado, y `diff list` y `diff apply` la muestran (`Made for:`, `Used with:`). Un
disco distinto, o este mismo después de haberlo escrito de otra forma, se rechaza. Los archivos de las primeras versiones
(`FXDIFF01`) hay que volver a crearlos.

### `diff list <destino> --diff ARCHIVO [partición]`

Compara los cambios con el disco y lista lo que se añadió (`+`), cambió (`~`) o quitó (`-`). Se lee cada archivo en los dos
lados, que es la única forma de estar seguro de lo que difiere, así que un disco grande tarda. Se puede parar y no escribe
nada.

### `diff apply <destino> <ARCHIVO> <copia> [--confirm "disk 3"] [--yes]`

Pide confirmación (un disco real necesita que escribas su nombre o `--confirm`, una imagen acepta `--yes`), hace una **copia de
seguridad verificada de todo el disco** en `<copia>` (guárdala en otro disco físico), escribe los cambios y luego vuelve a
comprobar el disco. El archivo de cambios se conserva. Cada bloque se comprueba justo antes de escribirlo y un disco que haya
cambiado desde entonces se rechaza.

Aplicar no es atómico. Si se interrumpe (corte de luz, disco que falla), ejecuta `diff apply` de nuevo con el mismo archivo:
mira cada bloque, salta los que ya son lo que los cambios dejan, escribe el resto y rechaza cualquier cosa inesperada. `diff
list` dice cuántos bloques ya están escritos. La copia que se hace al continuar es del disco tal como está entonces, así que
guarda también la del primer intento; la otra salida segura es restaurar la primera copia. La escritura no se puede parar una
vez que ha empezado, porque un disco a medio escribir es peor que uno terminado. Parar mientras se hace la copia es seguro.

### `diff discard <ARCHIVO> [--yes]`

Borra un archivo de cambios, después de preguntar. Solo borra archivos que sean archivos de cambios.

## Montar

### `mount <destino> [partición|all] [--rw] [--letter X: | --folder RUTA] [--hold SEGUNDOS] [--uid N] [--gid N] [--mask 022] [-o OPCIONES] [--background [--log ARCHIVO]]`

Muestra una partición como una unidad (Windows) o una carpeta (Linux, macOS) en tu explorador de archivos. Necesita WinFsp en
Windows, FUSE 3 en Linux y macFUSE en macOS. De solo lectura salvo con `--rw`.

| opción | significado |
|---|---|
| `--rw` | permitir escribir |
| `--letter X:` | Windows: la letra de unidad. Sin ella se toma una libre, contando hacia atrás desde la Z |
| `--folder RUTA` | Linux y macOS: dónde montar. Sin ella, una carpeta con el nombre de la partición dentro de `freeXplorer-rs` en tu carpeta personal |
| `--hold SEGUNDOS` | se desmonta sola pasado este tiempo. No se puede usar con `--background` |
| `--uid N`, `--gid N` | a quién pertenecen los archivos (Linux y macOS). Por defecto, el usuario que ejecuta el programa |
| `--mask 022` | bits de permiso que nadie tiene, como una umask (Linux y macOS). `022` muestra las carpetas como 755 y los archivos como 644. Un montaje en el que no se puede escribir nunca muestra bits de escritura |
| `-o OPCIONES` | opciones de FUSE como las toma `mount -o`, separadas por comas y repetibles: `allow_other`, `allow_root`, `default_permissions`, `noexec`, `nosuid`, `auto_unmount`... `ro` y `rw` significan lo mismo que omitir o dar `--rw` |
| `--background` | monta y sigue en segundo plano, sin terminal, hasta que el disco se desmonte desde fuera (`fusermount3 -u CARPETA`, `umount`) o el proceso reciba SIGTERM; lo que quedaba sin escribir se guarda antes |
| `--log ARCHIVO` | con `--background`, guarda en `ARCHIVO` lo que imprime la copia en segundo plano |

Sin `--background` el comando se queda en primer plano hasta que pulses Enter o Ctrl+C, y también termina cuando el disco se
desmonta desde fuera. Desmonta antes de desconectar el disco.

## Opciones de todos los comandos

Todos los comandos que abren un disco o una imagen aceptan estas (todos salvo `format`, `new-image`, `backup` y `restore`):

- `--diff ARCHIVO`: mira [Probar las cosas antes](#probar-las-cosas-antes).
- `--offset POS --size N`: la partición FATX empieza en el byte `POS` (`0x130EB0000`, `4G` o bytes sueltos) y mide `N` (`8G`,
  `512M`), para volcados y discos que no están organizados como los de una consola. Tiene que haber una firma XTAF o FATX en
  `POS`, y el tamaño tiene que ser exacto, porque decide dónde está la tabla de archivos.
- `--cutname`: acorta los nombres de más de 42 caracteres en vez de rechazarlos. Un nombre largo se convierte en su principio,
  una `~`, seis dígitos hexadecimales de un hash del nombre completo y su extensión, así que el mismo nombre da siempre el
  mismo resultado y los nombres que solo difieren después del corte siguen siendo distintos. El nombre largo sigue funcionando
  mientras se dé `--cutname`.
- `--allow-pc-disk`: permite escribir en un disco que el programa toma por un disco del PC. No lo hagas.

## Recetas

**Copiar un juego a un disco, y estar seguro de que llegó**

```
sudo freexplorer-rs put disk:sdb content ~/juegos/MiJuego '\Content\0000000000000000\4D5307E6' --dry-run
sudo freexplorer-rs put disk:sdb content ~/juegos/MiJuego '\Content\0000000000000000\4D5307E6' --verify
```

**Ensayar un cambio en un disco real, mirarlo y aplicarlo detrás de una copia de seguridad**

```
sudo freexplorer-rs put disk:sdb content ~/juegos/MiJuego '\Games' --diff ~/prueba.fxdiff
sudo freexplorer-rs ls disk:sdb content '\Games' --diff ~/prueba.fxdiff
sudo freexplorer-rs diff list disk:sdb --diff ~/prueba.fxdiff content
sudo freexplorer-rs diff apply disk:sdb ~/prueba.fxdiff /media/otro/antes.img --confirm "disk sdb"
```

**Un disco que empieza a fallar: sacarlo todo**

```
sudo freexplorer-rs backup disk:sdb /media/otro/xbox.img --tolerate-read-errors --max-unreadable 16M
freexplorer-rs fsck /media/otro/xbox.img content
freexplorer-rs get /media/otro/xbox.img content '\Content' ~/rescatado --tolerate-read-errors
freexplorer-rs recover /media/otro/xbox.img content --extract ~/recuperado
```

Desde la segunda línea, trabaja con la copia, no con el disco que falla.

**Un volumen que se rechaza por errores estructurales**

```
freexplorer-rs fsck practica.img content                          # ver qué está mal
freexplorer-rs fsck practica.img content --fix --diff arreglo.fxdiff   # ensayar la reparación, respondiendo las preguntas
freexplorer-rs diff list practica.img --diff arreglo.fxdiff content    # ver qué cambiaría
freexplorer-rs fsck practica.img content --fix                    # hacerlo de verdad, tras una copia de seguridad
```

**Montar para tu propio usuario, en segundo plano (Linux)**

```
sudo freexplorer-rs mount disk:sdb content --rw --folder /mnt/xbox --uid $(id -u) --gid $(id -g) --background
fusermount3 -u /mnt/xbox
```

**Practicar sin riesgo**

```
freexplorer-rs new-image practica.img --size 8G
freexplorer-rs format practica.img --all --dry-run
freexplorer-rs format practica.img --all --yes
freexplorer-rs mount practica.img content --rw --letter X: --hold 600
```

## Archivos que crea el programa

| archivo | lo crea | qué es |
|---|---|---|
| `NOMBRE.sha256` | `backup` | la suma de comprobación de la copia, y la marca de que está incompleta cuando lo está |
| `NOMBRE.bad-sectors.txt` | `backup`, `get` con `--tolerate-read-errors` | los rangos que no se pudieron leer y se rellenaron con ceros |
| `recovery-report.txt` | `recover --extract` | lo que vale cada archivo recuperado |
| `lost_found\FILE000`... | `fsck --fix` | cadenas de clústeres que no eran de nadie, guardadas como archivos |
| `lost_found\README.txt` | `fsck --fix` | qué carpetas se sacaron, y qué `FILE` guarda qué |
| `*.fxdiff` | `--diff` | los cambios de una prueba |
