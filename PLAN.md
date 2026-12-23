# PLAN — CodeTime language

Lenguaje de sistemas de bajo nivel. Archivos fuente: `.cdt`.

## La herramienta `codetime`

### Manifiesto: `codetime.toml`

Cada proyecto tiene un `codetime.toml` (formato TOML):

```toml
[proyecto]
name = "mi-app"
version = "0.1.0"

[dependencias]
math = "std"
fs = "std"

[[binario]]
name = "mi-app"
fuente = "src/main.cdt"
```

### Estructura de archivos de un proyecto

```
mi-proyecto/
├── codetime.toml        # manifiesto: nombre, versión, deps, binarios
├── src/
│   ├── main.cdt         # fuente del [[binario]] principal
│   └── modulo.cdt       # módulos internos del proyecto
├── tests/               # suite de pruebas (.cdt + salida esperada)
└── deps/                # paquetes de usuario (opcional, vía [dependencias])
```

- `codetime.toml` declara `[proyecto]` (nombre/versión),
  `[dependencias]` y uno o más `[[binario]]` con su `fuente`.
- Los `.cdt` de `src/` son el código del proyecto; `use <mod>`
  resuelve módulos entre ellos, en stdlib y en dependencias.
- `tests/` contiene casos `.cdt` con su salida esperada.
- `deps/` (o la ruta que indique cada dependencia) aloja
  paquetes `[paquete]` creados por usuarios.

### Paquetes y dependencias (librerías de usuario)

- **Paquetes `[paquete]`**: manifiesto de librería con
  `[[modulo]] nombre/fuente` (módulos exportados) +
  `[[binario]]` opcional (binario de prueba del paquete).
  La estructura es la misma que la de un proyecto, con
  `src/<nombre>.cdt` como módulo principal y `src/main.cdt`
  como binario de prueba.
- **Resolución de paquetes**: `use <mod>` busca el módulo en cada
  dependencia: si `<dir>/codetime.toml` existe, localiza
  `[[modulo]] nombre=<mod>` y abre `<dir>/<fuente>`; si no,
  fallback a `<dir>/<mod>.cdt`.
- **Deps transitivas**: al abrir el manifiesto de un paquete se
  procesan sus propias `[dependencias]`, con rutas relativas al
  paquete, y el paquete se autoincluye para que sus módulos se
  resuelvan de forma independiente.
- **Gestión de dependencias**: se pueden añadir y quitar
  dependencias desde la herramienta — al añadir una ruta se
  resuelve el nombre del paquete, se valida que sea identificador
  y se inserta `nombre = "path"` bajo `[dependencias]`
  (rechazando duplicados); al quitar se borra la línea.
  Funciona igual dentro de un `[paquete]` (deps propias).
- **`use <mod>`** resuelve en: stdlib, dependencias, directorio
  del fuente y directorio de trabajo.
