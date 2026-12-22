#!/usr/bin/env python3
"""Genera assets/paises.bin y assets/banderas.png, que la aplicación lleva dentro.

    npm pack @ip-location-db/geo-whois-asn-country && npm pack flag-icons
    (descomprimir cada uno en su carpeta)
    python3 tools/paises/generar.py <carpeta geo>/package <carpeta banderas>/package

Licencias y a quién hay que citar: LICENCIAS.md. El paquete dice CC0, pero sus
datos son CC BY 4.0 (NRO).
Hace falta node con playwright (dibuja las banderas) e ImageMagick.

paises.bin, comprimido con deflate:
    u8 cuántos países; de cada uno: código (2), nombre es, nombre en (u8 + UTF-8)
    dos listas (IPv4, y IPv6 por sus 48 primeros bits): u32 cuántos tramos; de
    cada uno: varint con lo que avanza su principio, y u8 de país (0 = ninguno)
"""
import csv, ipaddress, json, pathlib, struct, subprocess, sys, tempfile, zlib

geo, flags = map(pathlib.Path, sys.argv[1:3])
raiz = pathlib.Path(__file__).resolve().parents[2]
ANCHO, ALTO, COLUMNAS = 40, 30, 16


def tramos(archivo, quitar):
    """Lista de (dónde empieza, país), sin huecos ni solapes.

    El archivo trae tramos dentro de otros (una empresa que reparte los suyos):
    manda el de dentro. Y le pone país a alguna red de casa: fuera.
    """
    filas = []
    for a, b, p in csv.reader(open(geo / archivo)):
        a, b = ipaddress.ip_address(a), ipaddress.ip_address(b)
        if (a.is_global or b.is_global) and int(b) - int(a) + 1 >= 1 << quitar:
            filas.append((int(a) >> quitar, int(b) >> quitar, p))
    filas.sort(key=lambda f: (f[0], -f[1]))
    r, abiertos = [(0, "")], []

    def desde(a, p):
        if r[-1][0] == a:
            r.pop()
        if not r or r[-1][1] != p:
            r.append((a, p))

    def cerrar(hasta):
        while abiertos and (hasta is None or abiertos[-1][0] < hasta):
            fin = abiertos.pop()[0]
            while abiertos and abiertos[-1][0] <= fin:
                abiertos.pop()
            desde(fin + 1, abiertos[-1][1] if abiertos else "")

    for a, b, p in filas:
        cerrar(a)
        desde(a, p)
        abiertos.append((b, p))
    cerrar(None)
    assert all(x[0] < y[0] for x, y in zip(r, r[1:]))
    return r


listas = [tramos("geo-whois-asn-country-ipv4.csv", 0), tramos("geo-whois-asn-country-ipv6.csv", 80)]
codigos = sorted({p for l in listas for _, p in l if p})
# Sin bandera (códigos de organismos, no de países) no hay nada que enseñar.
codigos = [c for c in codigos if (flags / f"flags/4x3/{c.lower()}.svg").exists()]
indice = {c: i + 1 for i, c in enumerate(codigos)}
assert len(codigos) < 255

nombres = json.loads(subprocess.check_output(["node", "-e", """
const c = JSON.parse(process.argv[1]);
const n = l => { const d = new Intl.DisplayNames([l], {type: 'region'}); return c.map(x => d.of(x)); };
console.log(JSON.stringify([n('es'), n('en')]));""", json.dumps(codigos)]))

b = bytearray([len(codigos)])
for i, c in enumerate(codigos):
    b += c.encode()
    for l in nombres:
        t = l[i].encode()
        b += bytes([len(t)]) + t
for l in listas:
    b += struct.pack("<I", len(l))
    antes = 0
    for a, p in l:
        n, antes = a - antes, a
        while n > 127:
            b.append(n & 127 | 128)
            n >>= 7
        b += bytes([n, indice.get(p, 0)])
z = zlib.compressobj(9, zlib.DEFLATED, -15)
(raiz / "assets/paises.bin").write_bytes(z.compress(bytes(b)) + z.flush())

html = "<style>body{margin:0;width:%dpx;font-size:0;line-height:0}img{width:%dpx;height:%dpx}</style>" % (ANCHO * COLUMNAS, ANCHO, ALTO)
html += "".join(f'<img src="file://{(flags / f"flags/4x3/{c.lower()}.svg").resolve()}">' for c in codigos)
filas = -(-len(codigos) // COLUMNAS)
with tempfile.TemporaryDirectory() as d:
    (pathlib.Path(d) / "b.html").write_text(html)
    subprocess.check_call(["node", "-e", """
const {chromium} = require('playwright');
(async () => { const b = await chromium.launch(), p = await b.newPage({viewport: {width: +process.argv[2], height: +process.argv[3]}});
await p.goto('file://' + process.argv[1] + '/b.html'); await p.waitForLoadState('networkidle');
await p.screenshot({path: process.argv[1] + '/b.png'}); await b.close(); })();""", d, str(ANCHO * COLUMNAS), str(ALTO * filas)])
    subprocess.check_call(["convert", f"{d}/b.png", "-strip", "-colors", "256", "-define", "png:compression-level=9", f"PNG8:{raiz}/assets/banderas.png"])
print(len(codigos), "países;", *(len(l) for l in listas), "tramos;", len(b), "bytes sin comprimir")
