# Lo que lleva la aplicación para enseñar países

- `assets/paises.bin`: qué país corresponde a cada dirección. Sale de
  [geo-whois-asn-country](https://github.com/sapics/ip-location-db), con datos de
  la [Number Resource Organization](https://www.nro.net/) bajo
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Se han unido tramos
  contiguos, las IPv6 se han recortado a 48 bits y se ha cambiado el formato.
- `assets/banderas.png`: dibujadas a partir de
  [flag-icons](https://github.com/lipis/flag-icons), licencia MIT
  (`LICENSE-flag-icons`).

Los dos se rehacen con `generar.py`.
