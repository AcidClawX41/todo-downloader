# Cambios respecto a librqbit 9.1.0

Copias de <https://crates.io/crates/librqbit/9.1.0> y
<https://crates.io/crates/librqbit-tracker-comms/9.1.0> (Igor Katson, Apache-2.0;
ver `LICENSE` en cada una), con estos cambios. En el código llevan el comentario «Todo Downloader».

1. `PeerStats.have` y `PeerStats.peer_id`: qué parte del torrent tiene cada
   cliente conectado, para distinguir las semillas de quienes todavía
   descargan, y quién es, porque uno mismo puede estar conectado dos veces.
2. Con proxy SOCKS5 no se usan los trackers UDP. Un SOCKS5 solo lleva TCP, y a
   ellos se les hablaba directamente, enseñando la dirección de verdad.
3. `rust-tls` usa `reqwest/rustls-no-provider` y `sha1-crypto-hash`: la
   aplicación ya cifra con `ring` y el SHA-1 lo da el sistema, y traer además
   `aws-lc` obligaba a compilar otra biblioteca en C.
4. En `librqbit-tracker-comms`: si el equipo no tiene IPv6, usar IPv4. La
   sesión entera no abría.
5. Pausar y reanudar durante la comprobación inicial. Reanudar mientras se
   estaba parando dejaba el torrent en error; pausar justo al acabar no hacía
   nada, y uno añadido en pausa arrancaba sin buscar a nadie.
6. Una pieza recién bajada no está ni pedida ni hecha mientras se comprueba.
   Si se pausaba entonces, o no se podía leer, no la pedía nadie más y el
   torrent se quedaba al 99 % con semillas conectadas.
7. El motor tenía cada archivo abierto para escribir mientras el torrent
   estuviera en la lista, aun entero y en pausa. En Windows casi ningún otro
   programa podía abrirlo, y al borrarlo desde el Explorador desaparecía sin
   liberar el espacio. Ahora lo entero se tiene solo para leer y sin la marca de
   archivo con huecos, en pausa no se tiene nada abierto, y mientras está en uso
   Windows no deja borrarlo.
8. Un archivo que ya no está se dice (`FilesMissing`) al abrir y al reanudar.
   Antes se volvía a crear y a bajar entero. Y al abrir, un trozo que no
   coincide cuenta como roto: solo contaba el que no se podía leer.
9. En Linux y macOS, con el disco casi lleno `pwritev` escribe una parte sin
   dar error, y se daba por escrito.
10. Con un límite de velocidad por debajo de 16 KiB/s, que es lo que mide un
    trozo, no se bajaba ni se subía nada, y quitarlo no lo arreglaba. Y un
    cambio de límite vale también para lo que ya estaba esperando.
11. A dos torrents añadidos a la vez les tocaba el mismo número, y el segundo
    no entraba en la lista.
12. Cambiar los archivos elegidos durante la comprobación inicial daba error.
    Ahora se aplica al acabarla.
13. Lo bajado se apuntaba cada 16 MB, y ni al pausar ni al cerrar: a la vez
    siguiente se volvía a bajar. Ahora también al pausar y cada cinco
    segundos.
14. La lista de torrents, el `.torrent` y lo bajado se escriben aparte y se
    espera a que acaben antes de cambiarlos por los de antes. Con el disco
    lleno quedaban cortados y se perdía la lista entera.
15. Al abrir, uno de la lista que no se puede leer ya no deja sin los demás, y
    uno cuyo disco no está se queda en la lista con su error en vez de
    desaparecer.
16. Un archivo vacío en medio del torrent cortaba la cuenta de lo bajado, y el
    que iba detrás no llegaba nunca al 100 %.
17. `safe_names.rs`: los archivos se guardan con nombres que admita el sistema
    (en Windows, sin `:?*"<>|`, sin nombres reservados y sin dos que solo
    cambien en las mayúsculas; en todos, sin pasar de 255). Antes el torrent
    no se podía añadir.
18. Al abrir, si a un torrent le falta un archivo, solo se quita de su sitio el
    vacío que se acaba de crear (`remove_file_if_empty`). El punto 8 lo sabía
    porque no se podía leer, y quitar el torrent de la lista en ese momento
    borraba el archivo bueno.
19. `create_torrent`: con el último archivo vacío faltaba la suma del último
    trozo, y si todo acababa justo en un trozo sobraba una. Y los archivos van
    ordenados, no como los dé el disco.
20. Pausar justo entre dar por buena una pieza y sumarla a su archivo perdía la
    suma: al reanudar, ese archivo no llegaba al 100 % ni se cerraba.

Se han quitado `src/http_api`, `src/tests`, los ejemplos y la interfaz web, que
la aplicación no usa.

Para actualizar: copiar la versión nueva y volver a aplicar los 20.
