# Procedimiento prudente para probar discos Xbox 360 reales

[English](PHYSICAL_DISK_TEST_PLAN.md) · **Español**

Este documento no certifica el programa para cualquier disco, adaptador USB/SATA o consola. Sirve para reducir el riesgo al validar una unidad física.

## Lo que sí y lo que no se ha probado

El README de este proyecto declara que se probaron operaciones de lectura y escritura de archivos en un disco Xbox 360 real bajo Linux, tanto mediante acceso directo como mediante un montaje FUSE de lectura/escritura. También declara que las operaciones de copia de seguridad, formato y restauración se probaron solamente con imágenes y discos virtuales, y que no se probó en una consola un disco creado por el programa. Estas pruebas previas no sustituyen una validación con tu unidad, adaptador y sistema operativo.

Además, para esta versión se ejecutaron en Linux, con imágenes y dispositivos simulados (nunca con un disco físico):

- La batería automática de pruebas (`cargo test --workspace`), que incluye lecturas fallidas simuladas, cortes de corriente simulados con escrituras perdidas, desordenadas y a medias, una aplicación de `diff apply` interrumpida y reanudada, y el flujo de revisar, aplicar y descartar cambios desde la ventana.
- Un arranque real de la ventana en una pantalla virtual: montar una imagen, desmontarla desde fuera con `fusermount3 -u` y comprobar que la fila lo detecta, y abrir la ventana de cambios del modo de prueba.
- Un dispositivo simulado que solo acepta accesos de 4096 bytes alineados (`StrictSectors`) y cuenta los que no lo están: formateo, archivos, `fsck`, `put` y `get`, respaldo, respaldo tolerante, restauración, y cambios de prueba (`.fxdiff`) hechos a través de un adaptador de 512 y aplicados a través de uno de 4096, y al revés. Ningún acceso llegó desalineado.
- `fsck --fix` sobre volúmenes dañados al azar (cadenas rotas, tamaños, primeros clústeres, nombres de longitud imposible, carpetas pisadas con otros datos, carpetas sin clúster o enviadas a otra cadena): hasta 20.000 volúmenes comprobando que la reparación termina, que no quedan errores, que una segunda no pregunta nada y que los archivos que el daño no tocó siguen idénticos.
- Fuzzing (`fuzz/`) del escáner de particiones, de la apertura, lectura, comprobación, búsqueda de borrados y reparación de un volumen, del lector de `.fxdiff` y del de preferencias: cientos de miles de ejecuciones, que encontraron y permitieron corregir un bucle en `recover` ante carpetas que se apuntan a sí mismas.
- La compilación de `fx-core` y `fx-platform` para Windows (`x86_64-pc-windows-msvc`) y macOS (`aarch64-apple-darwin`). El módulo de montaje (WinFsp y macFUSE) y los programas que dependen de él no se compilaron para esos sistemas.

Nada de lo anterior se probó con discos con sectores realmente defectuosos, con una desconexión física, ni en Windows o macOS en ejecución. Los workflows de GitHub Actions del fork ahora intentan compilaciones completas de Release para seis combinaciones de sistema y arquitectura, pero una compilación correcta tampoco demuestra que el montaje funcione en ejecución ni que las operaciones con discos físicos sean seguras.

## Antes de conectar o modificar el disco

1. Usa una copia de seguridad completa del disco original. Guarda la imagen y su archivo `.sha256` en otro disco físico; no en la unidad Xbox que vas a probar. La creación de la copia verifica la lectura de la imagen por defecto.
2. Comprueba cuidadosamente el identificador del dispositivo (`disk:N`, por ejemplo `disk:sdb` en Linux). El identificador puede cambiar al desconectar y volver a conectar unidades. Los archivos de cambios (`.fxdiff`) ya no dependen de él, pero la orden que escribes sí.
3. Desmonta desde el sistema operativo todas las particiones de la unidad Xbox antes de abrirla para escritura. No uses `--allow-pc-disk` como solución rutinaria: es una excepción para unidades con volúmenes montados, no una confirmación de que el dispositivo sea el correcto.
4. No trabajes con una unidad que se desconecte, dé errores de E/S o tenga síntomas de fallo físico. Primero conserva una imagen recuperable, preferiblemente con herramientas especializadas si la unidad está fallando (véase más abajo `backup --tolerate-read-errors`).

## Secuencia de validación recomendada

1. Ejecuta `list` e `info disk:ID` y confirma modelo, capacidad e identificador. Si algo no coincide con la unidad esperada, detente.
   Mira también la línea del tamaño de sector. Un disco de consola suele salir como `512 B sectors` (o `512 B sectors, 4096 B physical` si es un 512e). Si sale `4096 B sectors`, el adaptador USB está en un modo 4K: el programa avisa y puede leer el contenido, pero prueba otro adaptador o modo si las particiones no se reconocen, y apunta el resultado.
2. Crea una copia completa: `backup disk:ID /ruta/en/otro/disco/xbox360.img`. Conserva juntos `xbox360.img` y `xbox360.img.sha256`. En Linux la comprobación posterior relee el archivo después de pedir al sistema que olvide su caché; si en tu sistema no puede hacerlo, el programa lo dice.
3. Ejecuta `fsck disk:ID content` y, si corresponde, comprueba también las demás particiones FATX. La primera comprobación debe ser sin `--fix`.
4. Si `fsck` informa errores estructurales, no montes la partición en lectura/escritura (el programa tampoco te deja) ni ejecutes `fsck --fix` sobre el disco original. Copia los datos recuperables a otro medio con `get` (que sí funciona con errores estructurales) y trabaja sobre una copia de la imagen. Un `get` sobre una carpeta que «da la vuelta» (`fsck` dice «loops back») la salta y lo cuenta como fallo en lugar de copiarla una y otra vez.
5. Practica primero las operaciones de escritura usando `--diff FILE`. Revisa el resultado con `diff list disk:ID --diff FILE content` (o con el botón «Try-out changes...» de la ventana) y descarta con `diff discard FILE`. No apliques ese archivo al disco original durante la primera ronda.
6. Para validar `put --verify` y `put --dry-run`, usa una imagen de disco. Comprueba que el modo de prueba no modifica el archivo de imagen y que los hashes coinciden en una copia pequeña. Al terminar, `put --verify` debe decir que releyó «from the drive» y que la estructura se comprobó de nuevo con 0 errores; si dice que el sistema no puede olvidar su caché, esa relectura puede haber salido de memoria.
7. Para probar `diff apply`, usa una segunda imagen descartable, guarda el respaldo en otro volumen, confirma que se puede abrir y verificar, aplica cambios menores y ejecuta `fsck` antes y después. Comprueba también que `--offset` y `--size` se rechazan. No empieces por hardware físico.
8. Prueba la reanudación sobre una imagen descartable con muchos cambios (decenas de archivos): lanza `diff apply` e interrúmpelo mientras escribe (por ejemplo con `kill -9` desde otra terminal, en una imagen grande para tener margen). Ejecuta `diff list` con el mismo `.fxdiff`: debe decir cuántos bloques ya están escritos. Vuelve a ejecutar `diff apply` con el mismo archivo: debe continuar, terminar con `fsck` limpio y dejar los archivos idénticos a los originales. Una tercera ejecución debe decir que no queda nada que aplicar. Si interrumpes durante el respaldo, todavía no se escribió nada en la imagen y el archivo de respaldo a medias se queda donde estaba: bórralo o usa otro nombre al volver a empezar.
9. Prueba el cambio de conexión sobre una imagen: crea un `.fxdiff`, mueve o renombra la imagen y ejecuta `diff list`. Debe funcionar y mostrar `Made for:` y `Used with:`. Con un disco físico, haz lo mismo desconectándolo y volviéndolo a conectar en otro puerto y comprueba que el `.fxdiff` sigue siendo válido aunque cambie `/dev/sdX`.
10. Si tienes un adaptador con modo de 4096 bytes (`list` lo muestra como `4096 B sectors`) y un disco sobre el que puedas probar: crea un `.fxdiff` con `--diff` con el disco conectado de una forma, desconéctalo, conéctalo del otro modo (512 o 4096) y ejecuta `diff list` con el mismo archivo. Debe aceptarlo y mostrar `Made for:` y `Used with:`. Aplicarlo sobre una imagen o disco descartable tiene que dejar los archivos idénticos. Apunta qué adaptador y qué modo usaste.
11. Solo después de superar las pruebas anteriores y tener un respaldo independiente, prueba una operación pequeña y reversible en una carpeta de prueba de un disco Xbox de repuesto: copia un archivo, usa `put --verify`, vuelve a leerlo, compara el hash, ejecuta `fsck` y elimina únicamente ese archivo. Desmonta siempre la partición antes de desconectar el disco.
12. Conserva el registro de los resultados, el sistema operativo, la versión del programa, el adaptador USB/SATA y el modelo del disco. Una prueba exitosa con un adaptador no valida todos los demás.

## Pruebas de la ventana

Con una imagen descartable (no con tu disco):

- Monta una partición y, desde otra terminal, desmóntala con `fusermount3 -u CARPETA`. En un segundo la fila debe volver a «sin montar» y el registro debe decir que se desmontó desde fuera. En Windows esto no se detecta: el controlador no lo indica.
- Si configuraste la regla udev de `packaging/` (véase «Running without administrator rights» en el README), comprueba sin `sudo` que `info disk:ID` abre el disco y que la ventana lo lista; `list --scan` sigue necesitando root. Comprueba también que un disco que no encaja con la regla sigue dando «permiso denegado».
- Cambia las opciones de montaje (carpeta, nombres largos, propietario, grupo, máscara, modo de prueba), cierra la ventana y ábrela de nuevo: deben seguir ahí, y «Allow writing» debe empezar desmarcada.
- Con el modo de prueba activo y algún cambio hecho, abre «Try-out changes...» y prueba «Review changes». Después prueba «Apply to the drive...» sobre una copia de la imagen y comprueba el respaldo. «Discard changes...» debe borrar solo el archivo de cambios.
- Crea una copia de seguridad marcando «Keep going past parts of the drive that can't be read» sobre un disco sano: no debe quedar marcada como incompleta. Al restaurar una copia incompleta, la ventana debe mostrar el aviso en rojo y no dejar continuar hasta marcar la casilla.

## Nuevas funciones de recuperación y sus límites

- `backup --tolerate-read-errors` puede recuperar sectores legibles y registrar los ilegibles, pero reemplaza los rangos dañados por ceros. Trabaja en dos pasadas: primero lo que se lee entero y después, sector a sector, lo que no se pudo. Conserva el archivo `.bad-sectors.txt` junto a la imagen. Se detiene y borra lo escrito si hay 64 MiB seguidos ilegibles (cámbialo con `--max-unreadable`), lo que casi siempre significa un cable suelto o un disco que dejó de responder. Puede tardar muchísimo en un disco que falla y se puede cancelar en cualquier momento.
- La restauración por línea de comandos rechaza una copia incompleta salvo que se escriba `--allow-incomplete`. La ventana la acepta solo si marcas expresamente la casilla.
- `get --tolerate-read-errors` hace lo mismo para rangos de archivos, no para errores de directorio o metadatos, y también tiene el tope `--max-unreadable`.
- `diff apply` crea y verifica el respaldo antes de escribir, pero no es transaccional. La alimentación eléctrica, la caché del dispositivo y un fallo físico pueden interrumpir la aplicación. Si ocurre, puedes volver a ejecutarlo con el mismo `.fxdiff` para continuar donde se quedó, o restaurar el respaldo verificado. El respaldo debe quedar en otra unidad física, y el programa no puede comprobarlo.
- Un corte de corriente sobre el volumen FATX puede dejar dañado lo que se estaba creando y aún no se había confirmado (una carpeta nueva, por ejemplo), no lo anterior. En las pruebas simuladas todo lo que se había confirmado antes sobrevivió, pero eso no sustituye un corte real.
- Un `.fxdiff` está atado al tamaño del disco y a lo que contiene, no a cómo está conectado. Eso significa que un clon exacto de un disco aceptaría los mismos cambios. Es seguro porque cada bloque se comprueba antes de escribirlo, y `diff apply` muestra `Made for:` y `Used with:` para que veas si es la unidad que querías.

## Pruebas de reparación y de recuperación (siempre sobre una imagen descartable)

Todo esto se hace con `new-image` o con una copia de un respaldo, nunca con el único ejemplar de tus datos.

1. `fsck --fix` sobre una carpeta ilegible. Haz una imagen con una carpeta con archivos (`new-image prueba.img --size 6G`, `mkdir`, `put`). Con un editor hexadecimal (o un script) cambia el primer byte de la entrada de uno de los archivos dentro de la carpeta por `0x90`, un largo de nombre que ninguna entrada puede tener. `fsck prueba.img content` debe decir «can't read the directory». `fsck prueba.img content --fix --no` debe mostrar la pregunta de marcar la entrada como borrada sin cambiar nada. Después `fsck ... --fix --diff arreglo.fxdiff`, responde que sí, y comprueba con `diff list` lo que cambiaría. Por último aplícalo de verdad (sobre una copia) y comprueba que `fsck` queda limpio, que los demás archivos de la carpeta se leen igual (compara hashes) y que lo que apuntaba la entrada está en `lost_found` como un `FILEnnn`.
2. Sacar una carpeta del árbol. Repite el daño sobre la propia carpeta (escribe bytes cualesquiera sobre su primer clúster, con el primer byte en `0x90`) y responde **no** a la primera pregunta (marcar) y **sí** a «Take the folder out instead?». Comprueba que la carpeta ya no está, que sus archivos y subcarpetas están en `lost_found` como `FILEnnn`, y que `lost_found/README.txt` dice qué carpeta era y en qué `FILE` están sus entradas. `--auto` y `--yes` no deben sacar nunca una carpeta: compruébalo con `--fix --yes` sobre otra copia de la misma imagen dañada.
3. La raíz ilegible. Daña una entrada de la raíz de la misma manera. `fsck --fix` solo debe ofrecer marcar las entradas, nunca sacar la raíz, y `--auto` debe repararla.
4. `recover`. Borra con `rm` varios archivos de tamaños distintos de una imagen que todavía no hayas modificado de otra forma, sin escribir nada después. `recover prueba.img content` debe listarlos como `intact`; `--extract carpeta` debe copiarlos con un `recovery-report.txt`, y los hashes deben coincidir con los originales. Escribe después archivos nuevos y repite: lo sobrescrito debe pasar a `scattered`, `contested` o `lost`. `recover` no debe escribir nunca en la imagen (compara el `.sha256` de la imagen antes y después).
5. Después de cualquier reparación, `fsck` completo, y si el volumen va a una consola, comprueba en la consola que lo reconoce antes de fiarte de él.

## Operaciones que deben seguir tratándose como experimentales

Hasta probarlas expresamente con discos físicos de prueba y verificar los resultados en una Xbox 360, evita:

- Formatear particiones de un disco original.
- Restaurar una imagen sobre un disco físico.
- Ejecutar `fsck --fix` directamente sobre el único ejemplar de tus datos, y sobre todo aceptar «Take the folder out instead?» o «End it after the first 4096?» en un disco real: se pierden los nombres de lo que había dentro.
- Suponer que una operación completada sin error garantiza que la consola reconocerá la unidad.

## Validación del código antes de compilarlo

Hace falta Rust 1.95 o más reciente (egui 0.37). En un entorno con Rust instalado, ejecuta desde la raíz del workspace:

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
FX_REPAIR_SEEDS=20000 cargo test -p fx_core random_damage   # opcional: muchos más volúmenes dañados al azar
```

El fuzzing (`fuzz/README.md`) y la guía completa de compilación (`docs/BUILDING.md`) están aparte. Estas comprobaciones de software son necesarias, pero no reemplazan las pruebas de hardware descritas arriba.
