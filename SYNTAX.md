# SINTAXIS — v1.0

**CodeTime language** — lenguaje de sistemas de bajo nivel. Compila a assembly x86-64.
Todo el toolchain es assembly puro; los binarios generados usan syscalls
directos, sin libc.

**Mezcla de influences**: sintaxis ligera tipo Python/JS + semántica de
memoria y mutabilidad tipo Rust.

---

## 1. Reglas globales

- Todo bloque usa `{ }` y **termina en `};`**. La indentación es libre.
- **`;` obligatorio** al final de cada sentencia.
- No hay `:` de bloque ni `end`.
- `if`/`elif`/`dum` llevan la condición **entre paréntesis**: `if (x < 10)`.
- Las variables son **inmutables por defecto**; `mut` habilita reasignación.
- La anotación `: tipo` **solo aplica a `int`/`float`/`bool`**; todo lo
  demás se infiere.

```python
fn main(): int {
    total: mut int = 0;
    i: mut int = 0;
    dum (i < 10) {
        total += i * 2;
        i += 1;
    };
    presi("{total} listo");
    return 0;
};
```

---

## 2. Tipos

La anotación `: tipo` solo se usa con numéricos y bool. Todo lo demás
(`texto`, structs, refs, punteros) lo infiere el compilador — **anotarlo
es error de sintaxis**.

| Literal            | Tipo      | Anotación | Ejemplo                    |
|--------------------|-----------|-----------|----------------------------|
| `25`, `-3`, `0xFF` | `int`     | `: int`   | `edad: int = 25;`          |
| `1.5`              | `float`   | `: float` | `precio: float = 1.5;`     |
| `true`/`false`     | `bool`    | `: bool`  | `activo: bool = true;`     |
| `".."`,`` ` ``     | `texto`   | nunca     | `nombre = "luna";`         |
| `'x'`              | `char`    | `: char`  | `letra: char = 'a';`       |
| `'ab'`             | `texto`   | nunca     | (comilla simple multi-char)|
| `Punto(1, 2)`      | `yapi`    | nunca     | `p = Punto(1, 2);`         |

```python
edad: int = 25;          // con tipo
total: int = 0;
x: int;                  // sin inicializar (necesita tipo)

nombre = "luna";         // texto → implícito
bandera: bool = true;    // bool → con tipo
p = Punto(1, 2);         // struct → implícito
r = &nombre;             // ref → implícito
```

| Tipo        | Descripción                                  |
|-------------|----------------------------------------------|
| `int`       | Entero 64 bits con signo (i64)               |
| `float`     | Doble precisión 64 bits (f64)               |
| `bool`      | `true` / `false`                             |
| `texto`     | Cadena UTF-8, inmutable                      |
| `char`      | Carácter/byte (64 bits, valor 0-255)         |
| `&T`        | Referencia inmutable segura (borrow)         |
| `&mut T`    | Referencia mutable segura (borrow)           |
| `ptr[T]`    | Puntero crudo — solo usable en `unsafe { }`  |
| `T` (`yapi`)| Tipo definido por el usuario, por valor      |

---

## 3. Variables y funciones

```python
fn suma(a: int, b: int): int {
    return a + b;
};

fn sin_tipo(x: int) {        // sin : tipo → se infiere del return
    presi("{x}");
};

x: int = 40;                 // inmutable por defecto
y: int = suma(x, 2);

contador: mut int = 0;       // mutable (única forma de reasignar)
contador += 1;

inmutable = "a";             // texto inmutable
inmutable = "b";             // ERROR: inmutable
```

Reglas:

- Toda variable es **inmutable por defecto**; `mut` habilita reasignación.
- Reasignar sin `mut` → error. Reasignar con otro tipo → error.
- Los parámetros de `fn` llevan tipo completo (son el contrato) y son
  inmutables salvo `mut` en la firma.
- `: tipo` de retorno en `fn` es opcional; si se omite se infiere.

---

## 4. Control de flujo

### `if` / `elif` / `else`

Cada bloque cierra con `};`; `elif`/`else` van después:

```python
if (x < 10) {
    presi("{x}");
};
elif (x == 10) {
    presi("{10}");
};
else {
    presi("{0}");
};
```

### `dum` — bucle mientras

```python
dum (x < 100) {
    x += 1;
};
```

### `for` — estilo JavaScript/C

Tres cláusulas: inicialización; condición; incremento. Como el `for`
clásico de JS:

```python
for (i: mut int = 0; i < 10; i++) {
    presi("{i}");
};

// también sin declaración previa:
for (j = 0; j < 100; j += 2) {
    presi("{j}");
};
```

- `init` declara/inicializa el contador (`i: mut int = 0`).
- `cond` se evalúa antes de cada vuelta; si es falsa, sale.
- `incr` corre al final de cada vuelta (`i++`, `i += 2`, etc.).
- `++`/`--` existen como operadores (`i++`, `i--`) — estilo JS/C.

### `ubah` — selección por valor o patrón

Sintaxis JS: `case valor:` con sentencias. **Sin `break`** — las ramas
son exclusivas automáticamente.

```python
ubah (x) {
    case 1:
        presi("uno");
    case 2:
    case 3:                     // ramas apiladas comparten cuerpo
        presi("pocos");
    defaut:
        presi("otro");
};
```

Por patrón (enums/structs):

```python
enum Forma {
    Circulo(radio: int);
    Cuadrado(lado: int);
};

f = Forma.Circulo(3);
ubah (f) {
    case Forma.Circulo(r):
        presi("{r}");
    case Forma.Cuadrado(l):
        presi("{l}");
    defaut:
        presi("desconocida");
};
```

---

## 5. Texto

```python
saludo = "hola";
vacio = "";
simple = 'mundo';
multilinea = ```
linea 1
linea 2
```;

largo = len(saludo);           // 4 — built-in del lenguaje
primera = saludo[0];           // 'h'
parte = saludo[1:3];           // "ol"
total = saludo + "!";          // concatena → texto nuevo
```

- `texto` es inmutable. `+` concatena creando uno nuevo.
- `len()`, `[i]` son built-ins — **no hay librería de texto**.
- Los índices son **bytes**, no caracteres Unicode (bajo nivel).
  Para Unicode se usará un paquete `utf8` más adelante.
- Los backticks `` ` `` crean `texto` multilínea, sin interpolación.
- Escapes en literales: `\n` `\t` `\r` `\0` `\"` `\'` `\\` `\e` (ESC=27).
  `\x..` NO es hex — escribe `\x` literal.

#### Comparaciones de texto

`==`, `!=`, `===`, `!==`, `<`, `<=`, `>`, `>=` comparan **por contenido**
(orden lexicográfico por bytes), no por puntero:

```python
a = "hola";
b = "hola";
igual = a == b;              // true (aunque sean objetos distintos)
orden = "abc" < "abd";       // true
```

#### char

- `'x'` (comilla simple, **un solo carácter crudo**) es `char`.
  `'ab'` o `"a"` siguen siendo `texto`.
- `char` ocupa 64 bits con el valor del byte; soporta las 6
  comparaciones y arrays `char[]`.
- `presi` imprime el glifo; `t[i]` de texto devuelve `int` (byte),
  comparable con literales `'0'`-`'9'` por igualdad numérica.
- No hay conversión implícita `char`↔`int` (estricto como Rust).

#### Paquete `txt` (stdlib)

`use txt;` — utilidades de texto en CodeTime puro:

```python
use txt;
n = txt.atoi("-42abc");       // -42  (parsea entero inicial)
b = txt.contiene("hola", "ol");// true (substring)
e = txt.empieza("hola", "ho"); // true
f = txt.termina("hola", "la"); // true
v = txt.veces("anana", "na");  // 2    (apariciones no solapadas)
```

### Arrays

```python
nums = [1, 2, 3];             // array → tipo int[] inferido
letras = ["a", "b"];          // texto[]

n = nums[0];                  // 1
nums[1] = 99;                 // mutable si el array es mut
largo = len(nums);            // 3
total = nums[0] + nums[1] + nums[2];
```

- `[a, b, c]` crea un array en memoria contigua.
- Tipo `T[]` inferido del primer elemento.
- `len()`, `[i]` funcionan igual que con `texto`.
- Arrays grandes se pasan por `&` (prestamo) o `ptr` en `unsafe`.

---

## 6. Punteros y memoria — filosofía Rust

**Seguro por defecto, `unsafe { }` para lo crudo.**

```python
fn seguro(): int {
    x: int = 5;
    r = &x;                 // ref inmutable — verificada
    return *r;              // desreferencia segura → 5
};

fn crudo(): int {
    x: int = 5;
    unsafe {
        p = &x as ptr[int]; // puntero crudo
        return *p;          // desreferencia unsafe — tu responsabilidad
    };
};
```

- `&x` / `&mut x` — referencias seguras, siempre verificadas.
- `ptr[T]` — solo dentro de bloques `unsafe { }` (no hay
  `unsafe` en expresiones sueltas): crear (`as ptr[T]`),
  desreferenciar (`*p`), aritmética. `p + n` / `p - n` avanzan
  **n bytes** (dirección cruda, no elementos).
- `unsafe fn` — propaga la obligación a los llamadores.
- `alocar(n)` / `liberar(p)` — memoria dinámica (mmap/munmap);
  devuelven `ptr`, uso dentro de `unsafe`.
- No hay `null`: `ptr` nace de `alocar` o `&x`.

---

## 7. Ownership y borrowing (memoria = Rust)

- **Move**: pasar un valor a una función que lo consume lo transfiere;
  usarlo después → error. `int`/`bool`/structs pequeños se copian.
- **`&`**: préstamo inmutable — no mutar el dueño mientras viva.
- **`&mut`**: préstamo mutable exclusivo — sin otros préstamos activos.
- **Lifetimes/NLL**: un préstamo no sobrevive a su dueño; muere en su
  último uso.
- **`drop` implícito**: al salir de scope se liberan los recursos.
  Cubre `alocar` (ptr), `texto` producido por `+`/`cstr`, y arrays
  `[a, b, ...]`. Los valores se mueven entre variables, argumentos
  de funciones y `return`; `__liberar` ignora silenciosamente
  punteros no registrados (literales/rodata) y detecta double-free.
  `liberar(x)` explícito funciona con cualquier valor poseído.
- Reasignar exige `mut`; con préstamos activos → error.

Errores que el checker rechaza: use-after-move, use-after-free de `&`,
aliasing `&mut`+`&`, mutar dueño con `&` vivo, `ptr` fuera de `unsafe`,
double-free de `alocar`.

---

## 8. `yapi` y `enum`

```python
yapi Punto {
    x: int;
    y: int;
};

p = Punto(1, 2);              // también Punto(x=1, y=2)
presi("{p.x + p.y}");

enum Forma {
    Circulo(radio: int);
    Cuadrado(lado: int);
};
```

- `yapi` = struct: campos fijos con tipo, bloque contiguo de memoria,
  se pasa por valor.
- `union` = campos **superpuestos** en la misma memoria (como C).
  Para reinterpretar bits — siempre dentro de `unsafe { }` al escribir.
- `enum` = tipo suma: variantes con datos, se inspecciona con `ubah`.

```python
union EnteroFloat {
    i: int;
    f: float;
};   // i y f comparten los mismos 8 bytes
```

---

## 9. Built-ins (keywords, sin paquetes)

### `presi` — imprimir (como `println!` de Rust)

Dos métodos de interpolación:

```python
// A) argumentos separados
presi(42);
presi("hola");
presi(true);
presi(1, "hola", 2.5);        // 1 hola 2.5
presi();                      // salto de línea

// B) interpolación {...} — {nombre}, {}, {0}, {expr}
nombre = "luna";
edad: int = 25;
total: int = 90;

presi("hola {nombre}");                    // hola luna
presi("esto es un saludo {}", nombre);     // placeholder posicional
presi("{} tiene {} años", nombre, edad);
presi("{0} + {0} = {1}", 5, 10);           // índices
presi("suma: {a + b}");                    // expresión completa
presi(`total: {total * 2}`);               // también en backticks
presi("{{literal}} {nombre}");             // {{ }} escapan llaves
```

- Se imprimen separados por espacio, termina en salto de línea.
- Detecta el tipo de cada valor: `int`→decimal, `bool`→`true/false`,
  `texto`→tal cual.

### Otros built-ins

```python
lee(buf);          // lee stdin en buffer → int (bytes leídos)
alocar(n)          // mmap → ptr[int]  (n = bytes)
liberar(p)         // munmap
typeof(x)          // "int", "texto", "bool", nombre del tipo
len(texto)         // largo de un texto
asm("...")         // escape hatch: emite el texto VERBATIM al .s
sisc(n, a1..a6)    // syscall Linux directo → int (rax)
datos(t)           // texto → ptr a sus bytes (NO NUL-terminado)
cstr(t)            // texto → ptr a copia NUL-terminada (para syscalls)
pint(p)            // ptr → int (misma dirección, bit a bit)
pptr(n)            // int → ptr (misma dirección, bit a bit)
fijar(x)           // x deja de ser poseído: su bloque de alocar NO se
                   // libera al salir del scope (fuga intencional)
```

### `alocar`/`liberar`/`fijar` — memoria manual

- `x = alocar(n)` crea un bloque de `n` bytes y marca `x` como **poseído**:
  al salir del scope (fin de función o bloque) el compilador emite
  `__liberar(x)` automáticamente — RAII aunque sea memoria cruda.
- `liberar(p)` libera explícitamente en el punto que elijas (mmap→munmap).
- `fijar(x)` **desarma** la posesión: el bloque sobrevive al scope.
  Es la forma de escapar un puntero (devolverlo, guardarlo en una
  struct/array, o dejarlo vivo para siempre = leak deliberado).
  `fijar` sobre un símbolo no poseído es no-op.

### `asm` — ensamblador inline (escape hatch)

```python
asm("\tmov rax, 42\n\tret\n");
```

- El contenido del `texto` se **desescapa** (`\n`, `\t`, `\"`, `\\`)
  y se copia literal al archivo `.s` generado, en el punto exacto
  donde aparece la llamada. Soporta múltiples líneas con `\n`.
- Es un escape hatch de bajo nivel: **no hay verificación** de lo que
  escribes. Tú eres responsable de:
  - Respetar el ABI interno del compilador (`rbp` = frame, los slots
    de variables están en `[rbp-N]`; `r12`–`r15` pueden contener
    temporales del compilador → guárdalos si los usas).
  - Mantener el stack alineado antes de `syscall`/`call`.
  - No depender de registros que el compilador asuma preservados.
- `asm` devuelve `void`; su uso típico es en `unsafe { }` o para
  builtins de syscall que la stdlib aún no cubre.
- Un `asm` mal formado falla en `as`/`ld`, no en CodeTime.

---

## 10. Sintaxis estilo JavaScript

```python
// Arrow functions
doble = (x: int) => x * 2;
triple = x => x * 3;

// Ternario
max = (a > b) ? a : b;

// Igualdad estricta y laxa
if (a === b) { ... };       // === valor
if (a == b)  { ... };       // == referencia/laxa

// Operadores lógicos JS
if (a && b || c) { ... };
if (!activo) { ... };
```

---

## 11. `use` — paquetes propios

```python
use math;
use fs;
use io;
use mem;
use time;
```

La stdlib se escribe **en el propio lenguaje** (.cdt), cero dependencias
externas. `texto` no es paquete: sus operaciones son built-ins.

| Paquete | Contenido                                            |
|---------|------------------------------------------------------|
| `math`  | abs, fabs, min, max, fmin, fmax, pot, fpot, raiz     |
| `fs`    | abrir, crear, leer_archivo, leer/escribir_fd, cerrar, tamano_archivo |
| `io`    | escribir, escribir_fd, leer_fd, cerrar (stdout/stdin) |
| `mem`   | copiar, cero (chunks de 8 bytes sobre ptr[int])       |
| `time`  | ahora, ahora_ms, dormir_ms                           |

Los paquetes se implementan sobre `sisc` (syscall directo) y
`alocar`/`liberar`. `fs`/`mem`/`time` requieren `unsafe { }` para
las operaciones con `ptr`.

---

## 12. Operadores

| Categoría   | Operadores                              |
|-------------|-----------------------------------------|
| Aritméticos | `+ - * / %`                             |
| Comparación | `== != < <= > >=` `=== !==`             |
| Lógicos     | `&&` `||` `!`                           |
| Bits        | `& \| ^ << >> ~`                        |
| Dirección   | `&x` `&mut x` `*p` `p + n` `p - n`        |
| Ternario    | `? :`                                   |
| Asignación  | `= += -= *= /= %= ++ --`               |

---

## 13. Tabla de equivalencias (Rust / C / Python / JS)

| Nuestro lenguaje      | Rust                    | C                    | Python               | JavaScript           |
|-----------------------|-------------------------|----------------------|----------------------|----------------------|
| `fn f(): int { }`     | `fn f() -> i64 { }`     | `int f() { }`        | `def f():`           | `function f() { }`   |
| `x: int = 25;`        | `let x: i64 = 25;`      | `int x = 25;`        | `x = 25`             | `let x = 25;`        |
| `x: mut int = 0;`     | `let mut x = 0;`        | `int x = 0;`         | `x = 0`              | `let x = 0;`         |
| `nombre = "luna";`    | `let nombre = "luna";`  | `char* nombre=...`   | `nombre = "luna"`    | `let nombre = "luna";` |
| `return x;`           | `return x;`             | `return x;`          | `return x`           | `return x;`          |
| `if (x < 10) { }`     | `if x < 10 { }`         | `if (x < 10) { }`    | `if x < 10:`         | `if (x < 10) { }`    |
| `elif`/`else`         | `else if`/`else`        | `else if`/`else`     | `elif`/`else`        | `else if`/`else`     |
| `dum (x < 10) { }`    | `while x < 10 { }`      | `while (x < 10) { }` | `while x < 10:`      | `while (x < 10) { }` |
| `for (i=0;i<n;i++)`   | `for i in 0..n`         | `for (i=0;i<n;i++)` | `for i in range(n)`   | `for (let i=0;i<n;i++)` |
| `ubah (x) { case v:`  | `match x { v => }`      | `switch (x) { case`  | —                    | `switch (x) { case`  |
| `defaut:`             | `_ =>`                  | `default:`           | `else:`              | `default:`           |
| `yapi Punto { x: int; }` | `struct Punto { x: i64 }` | `struct Punto { int x; }` | — (clase)     | (objeto `{}`)        |
| `enum Forma { ... }`  | `enum Forma { }`        | —                    | —                    | —                    |
| `presi("{x}")`        | `println!("{x}")`       | `printf("%d", x)`    | `print(f"{x}")`      | `` console.log(`${x}`) `` |
| `&x` / `*r`            | `&x` / `*r`             | `&x` / `*r`          | —                    | —                    |
| `ptr[T]`              | `*mut T` / `*const T`   | `T*`                 | —                    | —                    |
| `unsafe { }`           | `unsafe { }`            | —                    | —                    | —                    |
| `use math;`           | `use math;`             | `#include`           | `import math`        | `import`             |
| `&&` `||` `!`         | `&&` `||` `!`           | `&&` `||` `!`        | `and` `or` `not`     | `&&` `||` `!`        |
| `? :`                 | `if/else` expr          | `?:`                 | `a if c else b`      | `c ? a : b`          |
| `(x) => x * 2`        | `\|x\| x * 2`           | —                    | `lambda x: x*2`      | `x => x * 2`         |
| `texto`               | `String`/`&str`         | `char*`              | `str`                | `string`             |

---

## 14. Decisiones tomadas

- `float` → **sí**, f64 nativo.
- `++`/`--` → **sí**, estilo JS/C.
- `for` → `for (init; cond; incr)` estilo JS; sin `rango`.
- `impl`/métodos → **funciones libres** en v1; `impl` pospuesto.
- `union` → **sí**, campos superpuestos; escritura en `unsafe`.
- Generics/traits → **pospuestos** (v2 como mínimo).
- `===`/`!==` → `==` compara **por valor**; `===` exige mismo tipo
  exacto además del valor (strict).
- `texto[i]` → índices por **bytes**; Unicode vía paquete `utf8`.
- Arrays → `[a, b, c]` literal, tipo `T[]`, `len()`/`[i]` built-in.
- `unsafe` → **solo bloques** `unsafe { }`, nunca en expresiones.
