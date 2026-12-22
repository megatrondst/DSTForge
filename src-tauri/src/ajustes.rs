//! DSTForge v2.0.0 — Bloque 3B: pestaña «Ajustes»: energía (planes,
//! hibernación, inicio rápido), puntos de restauración, catálogo CERRADO de
//! tweaks de Windows 11 y limpiador seguro de bloatware AppX.
//!
//! Réplica en Rust de `core/ajustes.py` y de los handlers de
//! `limpieza.py` (`/api/ajustes/*`):
//!
//!   * `GET  /api/ajustes/estado`                    -> `_estado_ajustes()`
//!   * `POST /api/ajustes/energia/plan`              -> `_activar_plan_guid()`
//!   * `POST /api/ajustes/energia/desbloquear_maximo`-> `_desbloquear_maximo_rendimiento()`
//!   * `POST /api/ajustes/energia/hibernacion`       -> `_cambiar_hibernacion()`
//!   * `POST /api/ajustes/energia/inicio_rapido`     -> `_cambiar_inicio_rapido()`
//!   * `GET  /api/ajustes/restauracion`             -> `_listar_puntos_restauracion()`
//!   * `POST /api/ajustes/restauracion/crear`       -> `_iniciar_crear_punto()`
//!   * `GET  /api/ajustes/restauracion/estado`      -> `_estado_crear_punto()`
//!   * `POST /api/ajustes/tweaks/toggle`            -> `_toggle_tweak()`
//!   * `POST /api/ajustes/tweaks/restaurar_todo`    -> `_restaurar_todo()`
//!   * `GET  /api/ajustes/bloatware`                -> `listar_bloatware_appx()`
//!   * `POST /api/ajustes/bloatware/quitar`         -> `desinstalar_bloatware_appx()`
//!
//! El Registro se accede SIEMPRE vía PowerShell (sin la feature
//! `Win32_System_Registry`): scripts con `$ErrorActionPreference='Stop'` y
//! try/catch que emiten marcadores (`OK|…`, `OK`, `NOTFOUND`, `PERMISO`,
//! `FALLO|msg`), de modo que `red::ejecutar_proceso_publico` (argv aislado,
//! CREATE_NO_WINDOW) conserva rc + stdout + stderr. Los GUID de plan de
//! energía se validan con regex UUID ESTRICTA antes de tocar powercfg y se
//! pasan SIEMPRE como argumento argv aislado (nunca por shell). Los tweaks y
//! el bloatware usan catálogos CERRADOS: ningún texto del usuario se interpola
//! en comandos; la descripción de un punto de restauración se sanea (sin
//! comillas/comodines, máx. 120 chars) y se escapa duplicando `'`.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::api_common;
use crate::config;
use crate::red;
use crate::sistema;

// ---------------------------------------------------------------------------
// Constantes (réplica de core/ajustes.py)
// ---------------------------------------------------------------------------

/// GUID del esquema «Máximo rendimiento» (Ultimate Performance) que Windows
/// solo incluye de forma oculta; se desbloquea con -duplicatescheme.
const ULTIMATE_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

/// Nombres (en minúsculas) con los que puede aparecer el plan «Máximo
/// rendimiento»: -duplicatescheme genera un GUID NUEVO al duplicar la
/// plantilla, así que el plan también se detecta por nombre.
const NOMBRES_ULTIMATE: [&str; 2] = ["ultimate performance", "máximo rendimiento"];

/// Rutas del Registro usadas por los bloques de energía/arranque.
const CLAVE_POWER: &str = "SYSTEM\\CurrentControlSet\\Control\\Power";
const CLAVE_POWER_SESION: &str =
    "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power";
const RUTA_HIBERFIL: &str = "C:\\hiberfil.sys";

/// Clave CLSID del menú contextual clásico de Windows 11 (hack conocido:
/// crear InprocServer32 con valor por defecto «» devuelve el menú clásico).
const CLSID_MENU_CONTEXTUAL: &str = "Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32";

/// Longitud máxima aceptable de la descripción de un punto de restauración.
const DESC_MAX: usize = 120;

// ---------------------------------------------------------------------------
// Acceso al Registro vía PowerShell (ÚNICO punto de acceso)
// ---------------------------------------------------------------------------

/// Timeout de los scripts del Registro: son operaciones locales e inmediatas.
const PS_TIMEOUT_REG: Duration = Duration::from_secs(20);

/// Bloque catch común a todos los scripts del Registro: los tipos de excepción
/// son independientes del idioma de Windows; el catch genérico additionally
/// reconoce los mensajes «ruta/valor no encontrado» localizados como respaldo.
/// v2.0.x: PERMISO lleva el mensaje real de la excepción («PERMISO|detalle»)
/// para que `mensaje_fallo` NUNCA atribuya a falta de administrador un fallo
/// técnico (el detalle vía «FALLO|detalle» tampoco se mascará ya).
const CATCH_REG: &str = "catch [System.Management.Automation.ItemNotFoundException] { 'NOTFOUND' } \
catch [System.UnauthorizedAccessException] { 'PERMISO|' + $_.Exception.Message } \
catch [System.Security.SecurityException] { 'PERMISO|' + $_.Exception.Message } \
catch { if ($_.Exception.Message -match 'cannot find|not found|no se puede encontrar|no se encontró|was not found') { 'NOTFOUND' } else { 'FALLO|' + (($_.Exception.Message -replace \"`r`n|`n|`r\", ' ').Trim()) } }";

/// Ruta PowerShell de una clave (`HKLM:\…` / `HKCU:\…`).
fn ruta_ps(colmena: &str, subclave: &str) -> String {
    let raiz = if colmena == "HKLM" { "HKLM:" } else { "HKCU:" };
    format!("{raiz}\\{subclave}")
}

/// Interpreta la salida de un script del Registro con protocolo de marcadores.
/// Devuelve `(marcador, payload)`: el marcador es «OK|», «OK», «NOTFOUND»,
/// «PERMISO|», «PERMISO», «FALLO|» o «SIN_MARCADOR» (rc ≠ 0 sin salida
/// reconocible). Los prefijos se prueban de más largo a más corto para que
/// «PERMISO|detalle» no se confunda con el PERMISO pelado y «OK|json» con el
/// OK pelado.
///
/// v2.0.x (fix FALLO|…|OK): los scripts de escritura/borrado/emisión emiten un
/// «OK» PELADO (sin «|») y sus callers comparan `marcador == "OK"`; el parser
/// debe reconocerlo. Se acepta solo como línea EXACTA «OK» (tras trim), para
/// que texto sucio tipo «OKAY…» no se cuele como éxito; «OK|…» sigue
/// reconociéndose por prefijo (lectura con JSON).
fn marker_ps(out: &str, err: &str) -> (String, String) {
    for linea in out.lines().rev() {
        let linea = linea.trim();
        for pref in ["OK|", "FALLO|", "NOTFOUND", "PERMISO|", "PERMISO"] {
            if linea.starts_with(pref) {
                return (pref.to_string(), linea[pref.len()..].to_string());
            }
        }
        if linea == "OK" {
            return ("OK".to_string(), String::new());
        }
    }
    let detalle = err.trim();
    if !detalle.is_empty() {
        return ("SIN_MARCADOR".to_string(), detalle.to_string());
    }
    ("SIN_MARCADOR".to_string(), out.trim().to_string())
}

/// Mensaje de fallo normalizado a partir del par (rc, marcador, payload).
fn mensaje_fallo(rc: i32, marcador: &str, payload: &str) -> String {
    match marcador {
        // v2.0.x: NUNCA se afirma «faltan privilegios de administrador» aquí:
        // un UnauthorizedAccessException también ocurre sin elevación en claves
        // protegidas y con ACL raras estando elevado. Se reporta el motivo real.
        "PERMISO" | "PERMISO|" => {
            if payload.trim().is_empty() {
                "Windows denegó la operación de Registro (permisos)".to_string()
            } else {
                format!("Windows denegó la operación de Registro: {}", payload.trim())
            }
        }
        "FALLO|" => {
            if payload.is_empty() {
                format!("PowerShell devolvió el código {rc}")
            } else {
                payload.to_string()
            }
        }
        _ => {
            if payload.is_empty() {
                format!("PowerShell devolvió el código {rc}")
            } else {
                payload.to_string()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Plantillas de scripts PowerShell del Registro (puras y testeables)
// ---------------------------------------------------------------------------
// Todas llevan `$ErrorActionPreference='Stop'` al inicio y `-ErrorAction Stop`
// en cada cmdlet: ningún error no terminante puede llegar hasta el marcador
// final. `New-Item` (creación de claves intermedias) va con `-Force` y su
// objeto de clave se descarta con `| Out-Null` para que stdout SOLO contenga
// el marcador y `marker_ps` lo reconozca.

/// Script de LECTURA de un valor: emite «OK|{json}» o «NOTFOUND».
fn script_reg_leer(ruta: &str, nombre_ps: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop';\
try {{\
$item = Get-Item -LiteralPath '{ruta}' -ErrorAction Stop;\
if ($item.GetValueNames() -notcontains '{nombre_ps}') {{ 'NOTFOUND' }}\
else {{\
$k = $item.GetValueKind('{nombre_ps}');\
$v = $item.GetValue('{nombre_ps}');\
$tn = switch ($k) {{ 'String' {{ 'REG_SZ' }} 'ExpandString' {{ 'REG_EXPAND_SZ' }} 'DWord' {{ 'REG_DWORD' }} 'QWord' {{ 'REG_QWORD' }} 'MultiString' {{ 'REG_MULTI_SZ' }} 'Binary' {{ 'REG_BINARY' }} default {{ 'REG_SZ' }} }};\
if ($k -eq 'Binary') {{ $v = $null }};\
'OK|' + (@{{ tipo = $tn; valor = $v }} | ConvertTo-Json -Compress)\
}}\
}} {CATCH_REG}",
    )
}

/// Script de comprobación de existencia de una clave: emite «OK» o el catch.
fn script_reg_existe(ruta: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop';\
try {{ $null = Get-Item -LiteralPath '{ruta}' -ErrorAction Stop; 'OK' }} {CATCH_REG}",
    )
}

/// Script de ESCRITURA de un valor (crea la clave si falta): emite «OK».
fn script_reg_escribir(ruta: &str, nombre_ps: &str, valor_ps: &str, kind: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop';\
try {{\
if (-not (Test-Path -LiteralPath '{ruta}')) {{ New-Item -Path '{ruta}' -Force -ErrorAction Stop | Out-Null }};\
Set-ItemProperty -LiteralPath '{ruta}' -Name '{nombre_ps}' -Value {valor_ps} -Type {kind} -ErrorAction Stop;\
'OK'\
}} {CATCH_REG}",
    )
}

/// Script de BORRADO de un valor (si la clave/valor faltan: «OK»): emite «OK».
fn script_reg_borrar(ruta: &str, nombre_ps: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop';\
try {{\
if (-not (Test-Path -LiteralPath '{ruta}')) {{ 'OK'; exit }}\
if ((Get-Item -LiteralPath '{ruta}' -ErrorAction Stop).GetValueNames() -notcontains '{nombre_ps}') {{ 'OK'; exit }}\
Remove-ItemProperty -LiteralPath '{ruta}' -Name '{nombre_ps}' -ErrorAction Stop;\
'OK'\
}} {CATCH_REG}",
    )
}

/// Script de creación de una clave con su valor por defecto «»: emite «OK».
fn script_reg_clave_vacia(ruta: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop';\
try {{\
if (-not (Test-Path -LiteralPath '{ruta}')) {{ New-Item -Path '{ruta}' -Force -ErrorAction Stop | Out-Null }};\
Set-ItemProperty -LiteralPath '{ruta}' -Name '(default)' -Value '' -Type String -ErrorAction Stop;\
'OK'\
}} {CATCH_REG}",
    )
}

/// Script de eliminación de una clave y todo su árbol (si no existe: «OK»).
fn script_reg_eliminar(ruta: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop';\
try {{\
if (-not (Test-Path -LiteralPath '{ruta}')) {{ 'OK'; exit }}\
Remove-Item -LiteralPath '{ruta}' -Recurse -Force -ErrorAction Stop;\
'OK'\
}} {CATCH_REG}",
    )
}

/// Lee un valor del Registro. Devuelve `(existia, tipo_nombre, valor)`.
/// Nunca lanza: una clave o valor ausente devuelve `(false, None, None)`.
fn reg_leer_valor(colmena: &str, subclave: &str, nombre: &str) -> (bool, Option<String>, Option<Value>) {
    let ruta = ruta_ps(colmena, subclave);
    let nombre_ps = sistema::escapa_ps(nombre);
    let script = script_reg_leer(&ruta, &nombre_ps);
    let (rc, out, err) = sistema::ps_script(&script, PS_TIMEOUT_REG);
    let (marcador, payload) = marker_ps(&out, &err);
    if marcador == "OK|" {
        if let Ok(v) = serde_json::from_str::<Value>(&payload) {
            return (
                true,
                v.get("tipo").and_then(Value::as_str).map(String::from),
                v.get("valor").cloned(),
            );
        }
    }
    let _ = (rc, payload);
    (false, None, None)
}

/// True si la clave existe (nunca lanza).
fn reg_existe_clave(colmena: &str, subclave: &str) -> bool {
    let ruta = ruta_ps(colmena, subclave);
    let script = script_reg_existe(&ruta);
    let (_rc, out, err) = sistema::ps_script(&script, PS_TIMEOUT_REG);
    let (marcador, _) = marker_ps(&out, &err);
    marcador == "OK"
}

/// Crea la subclave si falta y escribe el valor (tipo exacto). Devuelve
/// `(ok, mensaje)`; nunca lanza.
fn reg_escribir_valor(
    colmena: &str,
    subclave: &str,
    nombre: &str,
    tipo: &str,
    valor: &Value,
) -> (bool, String) {
    let ruta = ruta_ps(colmena, subclave);
    let nombre_ps = sistema::escapa_ps(nombre);
    // El valor se interpola como literal seguro según su tipo: enteros para
    // DWORD/QWORD, cadena entre comillas simples duplicadas para REG_SZ.
    // v2.0.x: los literales numéricos/de array van ENTRE PARÉNTESIS porque
    // Set-ItemProperty los recibe en modo argumento de cmdlet, donde `[long]0`
    // o `@('a')` serían cadenas literales y fallaría la conversión al tipo.
    let valor_ps = match tipo {
        "REG_DWORD" | "REG_QWORD" => match valor.as_i64() {
            Some(n) => format!("([long]{n})"),
            None => return (false, format!("El valor de {nombre} no es un entero")),
        },
        "REG_MULTI_SZ" => match valor.as_array() {
            Some(partes) => {
                let elems: Vec<String> = partes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|s| format!("'{}'", sistema::escapa_ps(s)))
                    .collect();
                format!("(@({}))", elems.join(","))
            }
            None => return (false, format!("El valor de {nombre} no es una lista")),
        },
        _ => match valor.as_str() {
            Some(s) => format!("'{}'", sistema::escapa_ps(s)),
            None => return (false, format!("El valor de {nombre} no es una cadena")),
        },
    };
    let kind = match tipo {
        "REG_SZ" => "String",
        "REG_EXPAND_SZ" => "ExpandString",
        "REG_DWORD" => "DWord",
        "REG_QWORD" => "QWord",
        "REG_MULTI_SZ" => "MultiString",
        "REG_BINARY" => "Binary",
        _ => "String",
    };
    // v2.0.x: Set-ItemProperty/Remove-ItemProperty en lugar de Get-Item +
    // SetValue/DeleteValue: en algunos equipos el handle que devuelve
    // Get-Item del proveedor de registro NO permite escritura («Cannot write
    // to the registry key») aunque la ACL sea FullControl, y ese fallo se
    // enmascaraba como «Permiso denegado … administrador». New-Item usa -Path
    // porque -LiteralPath no existe en Windows PowerShell 5.1.
    let script = script_reg_escribir(&ruta, &nombre_ps, &valor_ps, &kind);
    let (rc, out, err) = sistema::ps_script(&script, PS_TIMEOUT_REG);
    let (marcador, payload) = marker_ps(&out, &err);
    if marcador == "OK" {
        return (true, String::new());
    }
    (false, mensaje_fallo(rc, &marcador, &payload))
}

/// Elimina un valor de una clave (si la clave/valor faltan: ok). Devuelve
/// `(ok, mensaje)`; nunca lanza.
fn reg_borrar_valor(colmena: &str, subclave: &str, nombre: &str) -> (bool, String) {
    let ruta = ruta_ps(colmena, subclave);
    let nombre_ps = sistema::escapa_ps(nombre);
    // v2.0.x: Remove-ItemProperty (ver nota en reg_escribir_valor): DeleteValue
    // sobre el handle de Get-Item falla con «Cannot write to the registry key»
    // en equipos donde ese handle no admite escritura.
    let script = script_reg_borrar(&ruta, &nombre_ps);
    let (rc, out, err) = sistema::ps_script(&script, PS_TIMEOUT_REG);
    let (marcador, payload) = marker_ps(&out, &err);
    if marcador == "OK" {
        return (true, String::new());
    }
    (false, mensaje_fallo(rc, &marcador, &payload))
}

/// Crea la clave con su valor por defecto «» (hack del menú contextual).
fn reg_escribir_clave_vacia(colmena: &str, subclave: &str) -> (bool, String) {
    let ruta = ruta_ps(colmena, subclave);
    // v2.0.x: Set-ItemProperty con el nombre especial «(default)» del proveedor
    // de registro escribe el valor sin nombre; evita SetValue sobre el handle
    // de Get-Item (ver nota en reg_escribir_valor) y New-Item -LiteralPath
    // (inexistente en Windows PowerShell 5.1).
    let script = script_reg_clave_vacia(&ruta);
    let (rc, out, err) = sistema::ps_script(&script, PS_TIMEOUT_REG);
    let (marcador, payload) = marker_ps(&out, &err);
    if marcador == "OK" {
        return (true, String::new());
    }
    (false, mensaje_fallo(rc, &marcador, &payload))
}

/// Elimina la clave y todo su árbol (si no existe: ok). Motivo: la
/// desactivación del menú contextual borra la clave CLSID; si el usuario
/// hubiera creado subclaves internas, borrarla a secas fallaría con
/// «clave no vacía».
fn reg_eliminar_clave(colmena: &str, subclave: &str) -> (bool, String) {
    let ruta = ruta_ps(colmena, subclave);
    let script = script_reg_eliminar(&ruta);
    let (rc, out, err) = sistema::ps_script(&script, PS_TIMEOUT_REG);
    let (marcador, payload) = marker_ps(&out, &err);
    if marcador == "OK" {
        return (true, String::new());
    }
    (false, mensaje_fallo(rc, &marcador, &payload))
}

// ---------------------------------------------------------------------------
// 1) Energía: planes (powercfg /list y /setactive)
// ---------------------------------------------------------------------------

/// Regex GUID (búsqueda dentro de línea, como `_GUID_RE.search`).
fn re_guid() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
            .unwrap()
    })
}

/// Regex «(contenido)» para extraer el nombre del plan.
fn re_parentesis() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\(([^()]*)\)").unwrap())
}

/// Parsea la salida de `powercfg /list` (español o inglés).
///
/// Formato típico (una línea por esquema):
///
///         Esquema de energía GUID:  381b4222-…  (Equilibrado) (*)
///         Power Scheme GUID: 381b4222-…  (Balanced) (*)
///
/// También tolera el formato antiguo con «*» delante del nombre. El plan
/// activo se detecta por el marcador «*»: «(Equilibrado) (*)» (ES),
/// «(Ultimate Performance) *» (EN real: asterisco FUERA de paréntesis, al
/// final de la línea) o el «*» inicial del formato clásico. Cada plan se
/// normaliza a {"guid", "nombre", "activo"}; el GUID se normaliza a
/// minúsculas para que el frontend empareje `select.value` con `plan_activo`.
fn parsear_powercfg_list(texto: &str) -> Vec<Value> {
    let mut planes = Vec::new();
    for linea in texto.replace('\x00', "").lines() {
        let Some(m) = re_guid().find(linea) else {
            continue;
        };
        let guid = m.as_str().to_lowercase();
        let activo = Regex::new(r"\(\s*\*\s*\)")
            .map(|r| r.is_match(linea))
            .unwrap_or(false)
            || linea.trim_end().ends_with('*')
            || linea.trim_start().starts_with('*');
        // El nombre vive entre paréntesis: se descarta «(*)», «(Active)»,
        // «(Activo)» y «(Activa)», que son marcadores, no nombres. Se toma el
        // GRUPO 1 (contenido sin paréntesis), como `re.findall` en Python.
        let mut nombre = String::new();
        for caps in re_parentesis().captures_iter(linea) {
            let Some(g) = caps.get(1) else { continue };
            let g = g.as_str().trim();
            if matches!(g.to_lowercase().as_str(), "*" | "active" | "activo" | "activa") {
                continue;
            }
            nombre = g.to_string();
            break;
        }
        planes.push(json!({ "guid": guid, "nombre": nombre, "activo": activo }));
    }
    planes
}

/// Lista los planes de energía disponibles. Nunca lanza.
///
/// Devuelve {"ok": bool, "planes": [...], "plan_activo": guid|None,
/// "ultimate_presente": bool, "error": str|None}.
fn listar_planes_energia() -> Value {
    let (rc, out, err) = red::ejecutar_proceso_publico(
        "powercfg",
        &["/list"],
        Duration::from_secs(30),
    );
    let mut texto = out.clone();
    if texto.trim().is_empty() {
        texto = err.clone();
    }
    let planes = parsear_powercfg_list(&texto);
    if planes.is_empty() && rc != 0 {
        let detalle = if !err.trim().is_empty() {
            err.clone()
        } else {
            out.clone()
        };
        let detalle = detalle.trim().to_string();
        let detalle: String = detalle.chars().take(300).collect();
        let error = if detalle.is_empty() {
            format!("powercfg devolvió el código {rc}")
        } else {
            detalle
        };
        return json!({
            "ok": false, "planes": [], "plan_activo": Value::Null,
            "ultimate_presente": false, "error": error,
        });
    }
    let plan_activo = planes
        .iter()
        .find(|p| p.get("activo").and_then(Value::as_bool) == Some(true))
        .and_then(|p| p.get("guid").and_then(Value::as_str).map(String::from));
    // El plan «Máximo rendimiento» se detecta por el GUID plantilla O por su
    // nombre (case-insensitive): -duplicatescheme crea un GUID nuevo y el plan
    // aparecería como «6010a62b-… (Ultimate Performance)».
    let ultimate = planes.iter().any(|p| {
        let g = p.get("guid").and_then(Value::as_str).unwrap_or("");
        let n = p.get("nombre").and_then(Value::as_str).unwrap_or("");
        g == ULTIMATE_GUID || NOMBRES_ULTIMATE.contains(&n.trim().to_lowercase().as_str())
    });
    json!({
        "ok": true, "planes": planes, "plan_activo": plan_activo,
        "ultimate_presente": ultimate, "error": Value::Null,
    })
}

/// Activa el plan de energía indicado. Devuelve `(ok, mensaje)`.
///
/// El GUID se valida de forma ESTRICTA (regex UUID completa) antes de
/// ejecutar `powercfg /setactive <guid>` con lista argv (nunca shell).
fn activar_plan_guid(guid: &str) -> (bool, String) {
    if !api_common::es_guid(guid) {
        return (false, "GUID de plan de energía no válido".to_string());
    }
    let guid = guid.trim().to_string();
    let (rc, out, err) = red::ejecutar_proceso_publico(
        "powercfg",
        &["/setactive", &guid],
        Duration::from_secs(30),
    );
    if rc != 0 {
        let detalle = if !err.trim().is_empty() { err.clone() } else { out.clone() };
        let detalle: String = detalle.trim().chars().take(300).collect();
        let detalle = if detalle.is_empty() {
            format!("powercfg devolvió el código {rc}")
        } else {
            detalle
        };
        return (false, format!("No se pudo activar el plan: {detalle}"));
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Energía ==="),
        format!("[{marca}] Plan de energía activado: {guid}"),
    ]);
    (true, "Plan de energía activado".to_string())
}

/// Añade el plan «Máximo rendimiento» (Ultimate) si aún no existe.
///
/// Ejecuta `powercfg -duplicatescheme e9a42b02-…` SOLO si el plan Ultimate no
/// aparece en `powercfg /list` — por GUID plantilla O por nombre — porque
/// Windows crea un GUID nuevo al duplicar la plantilla. Devuelve `(ok, mensaje)`.
fn desbloquear_maximo_rendimiento() -> (bool, String) {
    let info = listar_planes_energia();
    if info
        .get("ultimate_presente")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return (
            true,
            "El plan «Máximo rendimiento» ya está disponible en este equipo".to_string(),
        );
    }
    let (rc, out, err) = red::ejecutar_proceso_publico(
        "powercfg",
        &["-duplicatescheme", ULTIMATE_GUID],
        Duration::from_secs(30),
    );
    if rc != 0 {
        let detalle = if !err.trim().is_empty() { err.clone() } else { out.clone() };
        let detalle: String = detalle.trim().chars().take(300).collect();
        let detalle = if detalle.is_empty() {
            format!("powercfg devolvió el código {rc}")
        } else {
            detalle
        };
        return (false, format!("No se pudo desbloquear el plan: {detalle}"));
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Energía ==="),
        format!("[{marca}] Plan «Máximo rendimiento» desbloqueado ({ULTIMATE_GUID})"),
    ]);
    (
        true,
        "Plan «Máximo rendimiento» añadido: selecciónalo en el listado para activarlo".to_string(),
    )
}

// ---------------------------------------------------------------------------
// 1b) Hibernación (hiberfil.sys) e inicio rápido (HiberbootEnabled)
// ---------------------------------------------------------------------------

/// Estado de la hibernación y tamaño real de C:\hiberfil.sys.
///
/// El estado se lee del Registro (`HibernateEnabled` en
/// HKLM\SYSTEM\CurrentControlSet\Control\Power); si la clave no existe se usa
/// la presencia de hiberfil.sys como respaldo. Nunca lanza.
fn estado_hibernacion() -> Value {
    let mut activa = Value::Null;
    let (existia, _, valor) = reg_leer_valor("HKLM", CLAVE_POWER, "HibernateEnabled");
    if existia {
        if let Some(n) = valor.as_ref().and_then(Value::as_i64) {
            activa = json!(n != 0);
        }
    }
    if activa.is_null() {
        activa = json!(std::path::Path::new(RUTA_HIBERFIL).exists());
    }
    let mut tam: Option<u64> = None;
    if let Ok(meta) = std::fs::metadata(RUTA_HIBERFIL) {
        tam = Some(meta.len());
    }
    let hiberfil_gb = match tam {
        Some(t) if t > 0 => Some(sistema::redondear_1(t as f64 / (1024.0_f64).powi(3))),
        _ => None,
    };
    json!({
        "activa": activa,
        "hiberfil_bytes": tam,
        "hiberfil_gb": hiberfil_gb,
    })
}

/// Habilita/deshabilita la hibernación (`powercfg /h on|off`). `(ok, mensaje)`.
fn cambiar_hibernacion(habilitar: bool) -> (bool, String) {
    let (rc, out, err) = red::ejecutar_proceso_publico(
        "powercfg",
        &["/h", if habilitar { "on" } else { "off" }],
        Duration::from_secs(60),
    );
    if rc != 0 {
        let detalle = if !err.trim().is_empty() { err.clone() } else { out.clone() };
        let detalle: String = detalle.trim().chars().take(300).collect();
        let detalle = if detalle.is_empty() {
            format!("powercfg devolvió el código {rc}")
        } else {
            detalle
        };
        return (false, format!("No se pudo cambiar la hibernación: {detalle}"));
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Energía ==="),
        format!(
            "[{marca}] Hibernación {} (powercfg /h {})",
            if habilitar { "HABILITADA" } else { "DESACTIVADA" },
            if habilitar { "on" } else { "off" }
        ),
    ]);
    if habilitar {
        (true, "Hibernación habilitada".to_string())
    } else {
        (
            true,
            "Hibernación desactivada (se liberó el espacio de hiberfil.sys)".to_string(),
        )
    }
}

/// Lee HiberbootEnabled (inicio rápido). Devuelve {"valor", "activado"}.
fn leer_inicio_rapido() -> Value {
    let (existia, _, valor) = reg_leer_valor("HKLM", CLAVE_POWER_SESION, "HiberbootEnabled");
    if !existia {
        return json!({ "valor": Value::Null, "activado": Value::Null });
    }
    match valor.as_ref().and_then(Value::as_i64) {
        Some(v) => json!({ "valor": v, "activado": v == 1 }),
        None => json!({ "valor": Value::Null, "activado": Value::Null }),
    }
}

/// Conmuta el inicio rápido (HiberbootEnabled = 0/1). Devuelve `(ok, mensaje)`.
/// Registra el cambio en dstforge_log.txt.
fn cambiar_inicio_rapido(valor: i64) -> (bool, String) {
    if valor != 0 && valor != 1 {
        return (
            false,
            "El valor debe ser 0 (desactivado) u 1 (activado)".to_string(),
        );
    }
    let (ok, mensaje) = reg_escribir_valor(
        "HKLM",
        CLAVE_POWER_SESION,
        "HiberbootEnabled",
        "REG_DWORD",
        &json!(valor),
    );
    if !ok {
        return (false, mensaje);
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Arranque ==="),
        format!(
            "[{marca}] Inicio rápido {} (HiberbootEnabled={valor})",
            if valor == 1 { "ACTIVADO" } else { "DESACTIVADO" }
        ),
    ]);
    if valor == 1 {
        (true, "Inicio rápido activado".to_string())
    } else {
        (true, "Inicio rápido desactivado".to_string())
    }
}

// ---------------------------------------------------------------------------
// 2) Puntos de restauración (Get-ComputerRestorePoint / Checkpoint-Computer)
// ---------------------------------------------------------------------------

/// Sanea la descripción: recorta, quita comillas/comodines y limita largo.
fn saneamiento_descripcion(desc: &str) -> String {
    let s: String = desc
        .trim()
        .chars()
        .filter(|ch| *ch >= ' ')
        .collect();
    let s = s.replace('"', "").replace('`', "").replace('&', " y ");
    let s = s.trim().to_string();
    s.chars().take(DESC_MAX).collect()
}

/// Estado global de la creación asíncrona de puntos (lo sondea el frontend).
struct EstadoRestauracion {
    activo: bool,
    descripcion: String,
    inicio: Option<f64>,
    fin: Option<f64>,
    duracion_s: Option<f64>,
    ok: Option<bool>,
    mensaje: String,
}

impl Default for EstadoRestauracion {
    fn default() -> Self {
        Self {
            activo: false,
            descripcion: String::new(),
            inicio: None,
            fin: None,
            duracion_s: None,
            ok: None,
            mensaje: String::new(),
        }
    }
}

static REST_ESTADO: OnceLock<Mutex<EstadoRestauracion>> = OnceLock::new();

fn rest_estado() -> &'static Mutex<EstadoRestauracion> {
    REST_ESTADO.get_or_init(|| Mutex::new(EstadoRestauracion::default()))
}

/// Lista puntos de restauración y espacio de Protección del sistema.
///
/// Usa `Get-ComputerRestorePoint` (normalizando objeto único vs lista con
/// `a_lista`) y `vssadmin list shadowstorage` (parseo tolerante ES/EN de
/// «Used/Allocated Shadow Copy Space»). Nunca lanza.
fn listar_puntos_restauracion() -> Value {
    // v2.4: 'Stop' + try/catch — si Get-ComputerRestorePoint falla, el error
    // REAL sale por stderr con rc != 0 (antes 'SilentlyContinue' lo ocultaba
    // y la UI mostraba «sin puntos» como si estuviera todo bien).
    let script = "$ErrorActionPreference='Stop';\
try {\
$r=@(Get-ComputerRestorePoint | ForEach-Object { \
$o=[ordered]@{};\
$o.SEQ=[long]$_.SequenceNumber;\
$o.DATE=$_.ConvertToDateTime($_.CreationTime).ToString('yyyy-MM-dd HH:mm:ss');\
$o.DESC=[string]$_.Description;\
$o.TIPO=[long]$_.RestorePointType;\
$o });\
if($r.Count){ ConvertTo-Json -InputObject $r -Depth 3 -Compress }\
} catch { Write-Error $_; exit 1 }";
    let (rc, out, err) = sistema::ps_script(script, Duration::from_secs(120));
    let mut puntos = Vec::new();
    let mut error: Option<String> = None;
    if rc == 0 || !out.trim().is_empty() {
        if let Some(datos) = crate::api_common::extraer_json_lista(&out) {
            for p in crate::api_common::a_lista(Some(&datos)) {
                let numero = p.get("SEQ").and_then(Value::as_i64);
                let fecha = p
                    .get("DATE")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let descripcion = p
                    .get("DESC")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                puntos.push(json!({
                    "numero": numero, "fecha": fecha, "descripcion": descripcion,
                }));
            }
        }
    } else {
        let detalle = if !err.trim().is_empty() { err.clone() } else { out.clone() };
        let detalle: String = detalle.trim().chars().take(300).collect();
        error = Some(if detalle.is_empty() {
            "PowerShell no pudo consultar los puntos de restauración".to_string()
        } else {
            detalle
        });
    }
    json!({
        "ok": error.is_none(),
        "puntos": puntos,
        "espacio": espacio_proteccion_sistema(),
        "error": error,
    })
}

/// Regex «cantidad + unidad» de una línea real de vssadmin: «5.35 GB»
/// (USADO/ASIGNADO/Maximum Shadow Copy Storage space), «4,724,463,835 bytes»
/// o «4 724 463 835 bytes» (Espacio de copia shadow usado/asignado). La
/// palabra de unidad es obligatoria: GUIDs de volumen y porcentajes «(0%)»
/// nunca producen coincidencia.
fn re_vss_cantidad() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)([0-9](?:[0-9.,\s\u{00a0}]*[0-9])?)\s*(bytes?|kb|mb|gb|tb)\b").unwrap()
    })
}

/// Convierte una cantidad de vssadmin + unidad a bytes enteros (None si no).
///
/// «cantidad» puede traer separadores de millar (espacios, comas) o punto
/// decimal («5.35»). Un punto seguido de EXACTAMENTE 3 dígitos se trata como
/// separador de millar («4.724.463.835»); en cualquier otro caso es decimal.
fn vss_a_bytes(cantidad: &str, unidad: &str) -> Option<i64> {
    let mut s = cantidad.trim().to_string();
    for sep in [' ', '\u{00a0}', '\t'] {
        s = s.replace(sep, "");
    }
    if s.contains(',') && !s.contains('.') {
        s = s.replace(',', ""); // separador de millar «4,724,463,835»
    } else if s.contains('.') {
        // «4.724.463.835» -> millares; «5.35» -> decimal.
        if let Some((enteros, decimales)) = s.rsplit_once('.') {
            if !enteros.is_empty() && decimales.len() == 3 {
                s = s.replace('.', "");
            }
        }
    }
    let valor: f64 = s.parse().ok()?;
    let factor: f64 = match unidad.to_lowercase().as_str() {
        "b" | "byte" | "bytes" => 1.0,
        "kb" => 1024.0,
        "mb" => 1024.0_f64.powi(2),
        "gb" => 1024.0_f64.powi(3),
        "tb" => 1024.0_f64.powi(4),
        _ => return None,
    };
    Some((valor * factor).round() as i64)
}

/// Espacio usado/asignado de Protección del sistema vía vssadmin.
///
/// Parsea «Used/Allocated Shadow Copy … space» / «Espacio … usado/asignado»
/// (español e inglés) y convierte la cantidad a BYTES REALES según su unidad.
/// Así la salida real «Used Shadow Copy Storage space: 5.35 GB (0%)» se lee
/// como 5.35 GiB de bytes —y la UI muestra «5.35 GB»— en vez del bug «5350
/// bytes» («5.2 KB»). La unidad es OBLIGATORIA: números sin unidad (GUIDs de
/// volumen, porcentajes «(0%)») nunca se interpretan como tamaño. Devuelve
/// {"usado_bytes", "asignado_bytes"} con None cuando el dato no aparece.
fn espacio_proteccion_sistema() -> Value {
    let mut usado: Option<i64> = None;
    let mut asignado: Option<i64> = None;
    let (rc, out, err) = red::ejecutar_proceso_publico(
        "vssadmin",
        &["list", "shadowstorage"],
        Duration::from_secs(60),
    );
    let mut texto = out;
    if rc != 0 {
        texto.push_str(&err);
    }
    if texto.trim().is_empty() {
        return json!({ "usado_bytes": Value::Null, "asignado_bytes": Value::Null });
    }
    for linea in texto.lines() {
        let baja = linea.to_lowercase();
        if !baja.contains("shadow") {
            continue;
        }
        if !(baja.contains("used")
            || baja.contains("usado")
            || baja.contains("allocated")
            || baja.contains("asignado"))
        {
            continue; // p. ej. «Maximum Shadow Copy Storage space»: se ignora
        }
        let Some(cap) = re_vss_cantidad().captures(linea) else {
            continue;
        };
        let Some(bytes) = vss_a_bytes(&cap[1], &cap[2]) else {
            continue;
        };
        if baja.contains("used") || baja.contains("usado") {
            usado = Some(bytes);
        } else {
            asignado = Some(bytes);
        }
    }
    json!({ "usado_bytes": usado, "asignado_bytes": asignado })
}

/// Convierte el error de Checkpoint-Computer en un mensaje claro.
///
/// Cubre los dos rechazos típicos de Windows: la frecuencia de 24 horas (solo
/// se permite un punto al día) y la Protección del sistema desactivada en la
/// unidad del sistema. Devuelve None si no reconhece el patrón.
fn interpretar_error_checkpoint(texto: &str) -> Option<&'static str> {
    let t = texto.to_lowercase();
    if t.contains("24 h")
        || t.contains("24 hours")
        || t.contains("últimas 24")
        || t.contains("ultimas 24")
        || t.contains("within the last 24")
    {
        return Some("Windows ya creó un punto de restauración en las últimas 24 horas y no permite crear otro antes. Espera a que pase ese plazo e inténtalo de nuevo.");
    }
    if t.contains("protección del sistema")
        || t.contains("system protection is disabled")
        || t.contains("system protection is not enabled")
    {
        return Some("La Protección del sistema está desactivada para la unidad del sistema. Actívala en «Panel de control → Sistema y seguridad → Sistema → Protección del sistema» y vuelve a intentarlo.");
    }
    None
}

/// Crea el punto de restauración en segundo plano (nunca lanza).
fn hilo_crear_punto(descripcion: String) {
    let inicio = rest_estado()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .inicio
        .unwrap_or_else(sistema::ahora_epoch);
    let desc_esc = sistema::escapa_ps(&descripcion);
    // v2.4: 'Stop' + try/catch para que CUALQUIER fallo real de
    // Checkpoint-Computer (descripción vacía, Protección del sistema
    // desactivada, límite de 24 h, permisos) salga con rc != 0 y el texto
    // de error REAL por stderr, en vez de silenciarse con
    // 'SilentlyContinue' y reportar falsamente «PUNTO CREADO».
    let script = format!(
        "$ErrorActionPreference='Stop';\
try {{ Checkpoint-Computer -Description '{desc_esc}' -RestorePointType MODIFY_SETTINGS }} \
catch {{ Write-Error $_; exit 1 }};\
'HECHO'"
    );
    let (rc, out, err) = sistema::ps_script(&script, Duration::from_secs(600));
    let texto_error = {
        let t = out.replace("HECHO", "");
        let t = t.trim().to_string();
        if t.is_empty() { err.trim().to_string() } else { t }
    };
    let marca = api_common::marca_local();
    if rc == 0 && texto_error.is_empty() {
        // El log se escribe ANTES de marcar el fin: quien sondea el estado ya
        // puede leer la auditoría completa.
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Restauración ==="),
            format!(
                "[{marca}] PUNTO CREADO | {}",
                if descripcion.is_empty() { "(sin descripción)" } else { &descripcion }
            ),
        ]);
        let duracion = sistema::redondear_1(sistema::ahora_epoch() - inicio);
        let mut g = rest_estado().lock().unwrap_or_else(|e| e.into_inner());
        g.activo = false;
        g.fin = Some(sistema::ahora_epoch());
        g.ok = Some(true);
        g.mensaje = "Punto de restauración creado correctamente".to_string();
        g.duracion_s = Some(duracion);
    } else {
        let claro = interpretar_error_checkpoint(&texto_error);
        let detalle = if texto_error.is_empty() {
            format!("PowerShell devolvió el código {rc}")
        } else {
            texto_error.clone()
        };
        let detalle: String = detalle.chars().take(300).collect();
        let mensaje = match claro {
            Some(m) => m.to_string(),
            None => format!("No se pudo crear el punto: {detalle}"),
        };
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Restauración ==="),
            format!("[{marca}] FALLO | Punto de restauración | {}", mensaje.chars().take(200).collect::<String>()),
        ]);
        let duracion = sistema::redondear_1(sistema::ahora_epoch() - inicio);
        let mut g = rest_estado().lock().unwrap_or_else(|e| e.into_inner());
        g.activo = false;
        g.fin = Some(sistema::ahora_epoch());
        g.ok = Some(false);
        g.mensaje = mensaje;
        g.duracion_s = Some(duracion);
    }
}

/// Descripción automática cuando el usuario deja el campo vacío:
/// «DSTForge v{versión} - DD/MM/YYYY» (la fecha local sale de `marca_local`,
/// que devuelve «YYYY-MM-DD HH:MM:SS»; se reordena a DD/MM/YYYY).
fn descripcion_por_defecto() -> String {
    let marca = api_common::marca_local();
    let fecha = marca.get(..10).unwrap_or("");
    let dd_mm_yyyy = match fecha.split_once('-')
        .and_then(|(y, resto)| resto.split_once('-').map(|(m, d)| (y, m, d)))
    {
        Some((y, m, d)) => format!("{d}/{m}/{y}"),
        None => fecha.to_string(),
    };
    format!("DSTForge v{} - {}", env!("CARGO_PKG_VERSION"), dd_mm_yyyy)
}

/// Valida la descripción y lanza la creación en un hilo. Devuelve
/// `(ok, codigo_http, mensaje)`: 200 si la tarea arrancó, 409 si ya hay otra
/// creación en ejecución.
///
/// v2.4: si el campo viene vacío, se usa la descripción automática
/// «DSTForge v… - DD/MM/YYYY» (antes viajaba vacía y Windows la rechazaba,
/// quedando el punto «creado» solo en papel).
fn iniciar_crear_punto(descripcion: &str) -> (bool, u16, String) {
    let saneada = saneamiento_descripcion(descripcion);
    let desc = if saneada.is_empty() {
        descripcion_por_defecto()
    } else {
        saneada
    };
    let mut g = rest_estado().lock().unwrap_or_else(|e| e.into_inner());
    if g.activo {
        return (
            false,
            409,
            "Ya hay una creación de punto de restauración en curso".to_string(),
        );
    }
    g.activo = true;
    g.descripcion = desc.clone();
    g.inicio = Some(sistema::ahora_epoch());
    g.fin = None;
    g.duracion_s = None;
    g.ok = None;
    g.mensaje = String::new();
    drop(g);
    std::thread::Builder::new()
        .name("dstforge-restauracion".to_string())
        .spawn(move || hilo_crear_punto(desc))
        .ok();
    (true, 200, "Creando punto de restauración…".to_string())
}

/// Copia del estado de la creación con `transcurrida_s` (si está activa).
fn estado_crear_punto() -> Value {
    let g = rest_estado().lock().unwrap_or_else(|e| e.into_inner());
    let activo = g.activo;
    let inicio = g.inicio;
    let duracion_s = g.duracion_s;
    let base = json!({
        "activo": activo,
        "descripcion": g.descripcion.clone(),
        "inicio": inicio,
        "fin": g.fin,
        "duracion_s": duracion_s,
        "ok": g.ok,
        "mensaje": g.mensaje.clone(),
    });
    let mut estado = base;
    let transcurrida = if activo {
        inicio.map(|i| sistema::redondear_1(sistema::ahora_epoch() - i))
    } else {
        duracion_s
    };
    estado["transcurrida_s"] = json!(transcurrida);
    estado
}

// ---------------------------------------------------------------------------
// 3) Ajustes de Windows 11 — catálogo cerrado y reversible
// ---------------------------------------------------------------------------
// Cada objetivo declara: colmena, subclave, valor (nombre del valor del
// Registro), tipo («REG_DWORD» o «CLAVE»), y los valores a escribir al
// activar/desactivar. `desactivar: None` significa «eliminar el valor» (el
// estado original exacto se conserva en el respaldo JSON).

/// Un objetivo del Registro de un tweak.
struct Objetivo {
    colmena: &'static str,
    subclave: &'static str,
    /// None = objetivo de tipo CLAVE (la hack del menú contextual).
    valor: Option<&'static str>,
    tipo: &'static str,
    /// Valor a escribir al ACTIVAR (algunos ajustes solo escriben al activar).
    activar: Option<i64>,
    /// Valor a escribir al DESACTIVAR; None = eliminar el valor.
    desactivar: Option<i64>,
}

/// Un tweak del catálogo cerrado.
struct Tweak {
    id: &'static str,
    titulo: &'static str,
    descripcion: &'static str,
    categoria: &'static str,
    requiere_admin: bool,
    /// "explorer" | "sistema" | None.
    requiere_reinicio: Option<&'static str>,
    objetivos: &'static [Objetivo],
}

const TWEAKS: &[Tweak] = &[
    Tweak {
        id: "telemetria_basica",
        titulo: "Telemetría de diagnóstico mínima",
        descripcion: "Limita los datos de diagnóstico que Windows envía a Microsoft al nivel mínimo (AllowTelemetry=0).",
        categoria: "Privacidad",
        requiere_admin: true,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKLM",
            subclave: "SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection",
            valor: Some("AllowTelemetry"),
            tipo: "REG_DWORD",
            activar: Some(0),
            desactivar: Some(1),
        }],
    },
    Tweak {
        id: "busqueda_web",
        titulo: "Desactivar búsqueda web (Bing) en el menú Inicio",
        descripcion: "La búsqueda del menú Inicio consulta solo el equipo, sin sugerencias web de Bing.",
        categoria: "Privacidad",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKCU",
            subclave: "Software\\Policies\\Microsoft\\Windows\\Explorer",
            valor: Some("DisableSearchBoxSuggestions"),
            tipo: "REG_DWORD",
            activar: Some(1),
            desactivar: None,
        }],
    },
    Tweak {
        id: "sugerencias_inicio",
        titulo: "Desactivar sugerencias y contenido patrocinado en Inicio",
        descripcion: "Elimina «Sugerencias» y contenido patrocinado del menú Inicio y de Configuración (ContentDelivery).",
        categoria: "Privacidad",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[
            Objetivo {
                colmena: "HKCU",
                subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
                valor: Some("SubscribedContent-338388Enabled"),
                tipo: "REG_DWORD",
                activar: Some(0),
                desactivar: None,
            },
            Objetivo {
                colmena: "HKCU",
                subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
                valor: Some("SubscribedContent-338389Enabled"),
                tipo: "REG_DWORD",
                activar: Some(0),
                desactivar: None,
            },
            Objetivo {
                colmena: "HKCU",
                subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
                valor: Some("SubscribedContent-353698Enabled"),
                tipo: "REG_DWORD",
                activar: Some(0),
                desactivar: None,
            },
            Objetivo {
                colmena: "HKCU",
                subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
                valor: Some("SubscribedContent-310093Enabled"),
                tipo: "REG_DWORD",
                activar: Some(0),
                desactivar: None,
            },
        ],
    },
    Tweak {
        id: "menu_contextual",
        titulo: "Menú contextual clásico de Windows 11",
        descripcion: "Devuelve el menú contextual completo clásico (requiere reiniciar el Explorador de Windows).",
        categoria: "Interfaz",
        requiere_admin: false,
        requiere_reinicio: Some("explorer"),
        objetivos: &[Objetivo {
            colmena: "HKCU",
            subclave: CLSID_MENU_CONTEXTUAL,
            valor: None,
            tipo: "CLAVE",
            activar: None,
            desactivar: None,
        }],
    },
    Tweak {
        id: "modo_juego",
        titulo: "Modo Juego de Windows",
        descripcion: "Activa o desactiva el modo Juego automático de Windows (GameBar\\AutoGameModeEnabled).",
        categoria: "Rendimiento",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKCU",
            subclave: "Software\\Microsoft\\GameBar",
            valor: Some("AutoGameModeEnabled"),
            tipo: "REG_DWORD",
            activar: Some(1),
            desactivar: Some(0),
        }],
    },
    Tweak {
        id: "hags",
        titulo: "Programación de GPU acelerada por hardware (HAGS)",
        descripcion: "Activa la programación de GPU acelerada por hardware (requiere reiniciar el equipo).",
        categoria: "Rendimiento",
        // HKLM\SYSTEM\...\GraphicsDrivers: escribir HwSchMode exige elevación.
        requiere_admin: true,
        requiere_reinicio: Some("sistema"),
        objetivos: &[Objetivo {
            colmena: "HKLM",
            subclave: "SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers",
            valor: Some("HwSchMode"),
            tipo: "REG_DWORD",
            activar: Some(2),
            desactivar: Some(1),
        }],
    },
    Tweak {
        id: "sin_publicidad_inicio",
        titulo: "Sin publicidad ni ID de anuncios en Inicio",
        descripcion: "Desactiva el ID de publicidad de Windows y el contenido sugerido/patrocinado del menú Inicio (AdvertisingInfo y ContentDeliveryManager).",
        categoria: "Privacidad",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[
            Objetivo {
                colmena: "HKCU",
                subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo",
                valor: Some("Enabled"),
                tipo: "REG_DWORD",
                activar: Some(0),
                desactivar: Some(1),
            },
            Objetivo {
                colmena: "HKCU",
                subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
                valor: Some("SubscribedContent-338388Enabled"),
                tipo: "REG_DWORD",
                activar: Some(0),
                desactivar: None,
            },
        ],
    },
    Tweak {
        id: "sin_historial_actividad",
        titulo: "Sin historial de actividad ni timeline",
        descripcion: "Desactiva el historial de actividad y la recuperación de tareas entre dispositivos (EnableActivityFeed=0, directiva de equipo).",
        categoria: "Privacidad",
        requiere_admin: true,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKLM",
            subclave: "SOFTWARE\\Policies\\Microsoft\\Windows\\System",
            valor: Some("EnableActivityFeed"),
            tipo: "REG_DWORD",
            activar: Some(0),
            desactivar: None,
        }],
    },
    Tweak {
        id: "desactivar_copilot",
        titulo: "Desactivar Copilot",
        descripcion: "Oculta y desactiva Copilot en Windows mediante la directiva TurnOffWindowsCopilot=1.",
        categoria: "Windows AI",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKCU",
            subclave: "Software\\Policies\\Microsoft\\Windows\\WindowsCopilot",
            valor: Some("TurnOffWindowsCopilot"),
            tipo: "REG_DWORD",
            activar: Some(1),
            desactivar: None,
        }],
    },
    Tweak {
        id: "desactivar_recall",
        titulo: "Desactivar Recall (análisis de datos de IA)",
        descripcion: "Desactiva el análisis de datos de IA de Windows (DisableAIDataAnalysis=1): Recall no captura instantáneas de pantalla.",
        categoria: "Windows AI",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKCU",
            subclave: "Software\\Policies\\Microsoft\\Windows\\WindowsAI",
            valor: Some("DisableAIDataAnalysis"),
            tipo: "REG_DWORD",
            activar: Some(1),
            desactivar: None,
        }],
    },
    Tweak {
        id: "reducir_efectos_visuales",
        titulo: "Reducir efectos visuales (sin transparencia)",
        descripcion: "Desactiva los efectos de transparencia de la interfaz (EnableTransparency=0): Windows responde más rápido con menos animaciones.",
        categoria: "Interfaz",
        requiere_admin: false,
        requiere_reinicio: None,
        objetivos: &[Objetivo {
            colmena: "HKCU",
            subclave: "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
            valor: Some("EnableTransparency"),
            tipo: "REG_DWORD",
            activar: Some(0),
            desactivar: Some(1),
        }],
    },
];

/// True si el tweak del catálogo cerrado exige privilegios de administrador
/// (cualquier objetivo en HKLM). Los tweaks de solo-HKCU funcionan SIN
/// elevación: el handler de toggle solo comprueba `es_admin()` cuando esto
/// devuelve true (nunca se bloquea un ajuste de usuario).
fn tweak_requiere_admin(id_ajuste: &str) -> bool {
    TWEAKS
        .iter()
        .find(|t| t.id == id_ajuste.trim())
        .map(|t| t.requiere_admin)
        .unwrap_or(false)
}

/// Ids de tweaks renombrados en versiones anteriores (v1.7.0: «telemetria»
/// pasó a llamarse «telemetria_basica»). Los respaldos JSON antiguos siguen
/// siendo válidos: `_restaurar_todo` y «respaldado» los traducen al id nuevo.
const IDS_ALIAS_VIEJO: [(&str, &str); 1] = [("telemetria", "telemetria_basica")];

/// Traduce un id legacy de respaldo al id actual del catálogo.
fn id_desde_alias(id_ajuste: &str) -> &str {
    IDS_ALIAS_VIEJO
        .iter()
        .find(|(viejo, _)| *viejo == id_ajuste)
        .map(|(_, nuevo)| *nuevo)
        .unwrap_or(id_ajuste)
}

/// Ruta de `dstforge_tweaks_backup.json` (carpeta de datos activa).
fn ruta_respaldo_tweaks() -> std::path::PathBuf {
    config::directorio_datos().join("dstforge_tweaks_backup.json")
}

/// Lee el respaldo JSON de tweaks; devuelve {} si no existe. Nunca lanza.
fn leer_respaldo_tweaks() -> Value {
    std::fs::read_to_string(ruta_respaldo_tweaks())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// Escribe el respaldo con escritura atómica. True si se escribió.
fn guardar_respaldo_tweaks(datos: &Value) -> bool {
    sistema::escribir_json_atomico(&ruta_respaldo_tweaks(), datos)
}

/// Captura el estado ACTUAL exacto de un objetivo (para el respaldo).
fn snapshot_objetivo(obj: &Objetivo) -> Value {
    if obj.tipo == "CLAVE" {
        let existia = reg_existe_clave(obj.colmena, obj.subclave);
        return json!({
            "colmena": obj.colmena, "subclave": obj.subclave, "valor": Value::Null,
            "tipo": "CLAVE", "existia": existia,
        });
    }
    let nombre = obj.valor.unwrap_or("");
    let (existia, tipo_nombre, valor) = reg_leer_valor(obj.colmena, obj.subclave, nombre);
    json!({
        "colmena": obj.colmena,
        "subclave": obj.subclave,
        "valor": nombre,
        "tipo_nombre": tipo_nombre.unwrap_or_else(|| "REG_DWORD".to_string()),
        "existia": existia,
        "valor_original": valor.unwrap_or(Value::Null),
    })
}

/// Aplica (activar/desactivar) un objetivo. Devuelve `(ok, mensaje)`.
fn aplicar_objetivo(obj: &Objetivo, activar: bool) -> (bool, String) {
    if obj.tipo == "CLAVE" {
        if activar {
            reg_escribir_clave_vacia(obj.colmena, obj.subclave)
        } else {
            reg_eliminar_clave(obj.colmena, obj.subclave)
        }
    } else {
        let nombre = obj.valor.unwrap_or("");
        let valor = if activar { obj.activar } else { obj.desactivar };
        match valor {
            None => {
                // «Desactivar» de un valor que solo existe cuando se activa:
                // se elimina.
                reg_borrar_valor(obj.colmena, obj.subclave, nombre)
            }
            Some(v) => reg_escribir_valor(obj.colmena, obj.subclave, nombre, obj.tipo, &json!(v)),
        }
    }
}

/// Estado actual de un objetivo: {"activado", "valor_actual"} (nunca lanza).
fn estado_objetivo(obj: &Objetivo) -> Value {
    if obj.tipo == "CLAVE" {
        let existe = reg_existe_clave(obj.colmena, obj.subclave);
        // Ausente -> None («sin cambio»: el hack nunca se aplicó explícitamente);
        // presente -> activado.
        return json!({
            "activado": if existe { json!(true) } else { Value::Null },
            "valor_actual": if existe { json!("") } else { Value::Null },
        });
    }
    let (existia, _, valor) = reg_leer_valor(obj.colmena, obj.subclave, obj.valor.unwrap_or(""));
    if !existia {
        return json!({ "activado": Value::Null, "valor_actual": Value::Null });
    }
    match valor.as_ref().and_then(Value::as_i64) {
        Some(numero) => json!({
            "activado": numero == obj.activar.unwrap_or(0),
            "valor_actual": numero,
        }),
        None => json!({ "activado": Value::Null, "valor_actual": Value::Null }),
    }
}

/// Estado completo del catálogo: id, títulos, estado actual y respaldo.
fn estado_tweaks() -> Vec<Value> {
    let respaldo = leer_respaldo_tweaks();
    TWEAKS
        .iter()
        .map(|ajuste| {
            let objetivos_est: Vec<Value> = ajuste.objetivos.iter().map(estado_objetivo).collect();
            let activados: Vec<Option<bool>> = objetivos_est
                .iter()
                .map(|o| o.get("activado").and_then(Value::as_bool))
                .collect();
            let estado = if activados.iter().any(|a| *a == Some(true)) {
                "activado"
            } else if activados.iter().any(|a| *a == Some(false)) {
                "desactivado"
            } else {
                "sin_cambio"
            };
            let respaldado = respaldo.get(ajuste.id).is_some()
                || IDS_ALIAS_VIEJO.iter().any(|(viejo, nuevo)| {
                    *nuevo == ajuste.id && respaldo.get(*viejo).is_some()
                });
            json!({
                "id": ajuste.id,
                "titulo": ajuste.titulo,
                "descripcion": ajuste.descripcion,
                "categoria": ajuste.categoria,
                "requiere_admin": ajuste.requiere_admin,
                "requiere_reinicio": ajuste.requiere_reinicio,
                "estado": estado,
                "activado": activados.iter().any(|a| *a == Some(true)),
                "respaldado": respaldado,
                "valor_actual": objetivos_est
                    .first()
                    .and_then(|o| o.get("valor_actual"))
                    .cloned()
                    .unwrap_or(Value::Null),
            })
        })
        .collect()
}

/// Activa/desactiva un ajuste del catálogo cerrado. Devuelve `(ok, mensaje)`.
///
/// Antes del PRIMER cambio de cada ajuste se respalda su estado original
/// exacto (valor, tipo o clave/valor ausente) en dstforge_tweaks_backup.json con
/// escritura atómica: si el respaldo no se puede escribir, NO se toca el
/// sistema. El cambio se audita en dstforge_log.txt.
fn toggle_tweak(id_ajuste: &str, activar: bool) -> (bool, String) {
    let Some(ajuste) = TWEAKS.iter().find(|t| t.id == id_ajuste.trim()) else {
        let cortado: String = id_ajuste.chars().take(80).collect();
        return (false, format!("Ajuste desconocido: {cortado}"));
    };
    let mut respaldo = leer_respaldo_tweaks();
    if respaldo.get(ajuste.id).is_none() {
        // 1) Respaldo del estado original exacto ANTES de tocar nada.
        let entradas: Vec<Value> = ajuste.objetivos.iter().map(snapshot_objetivo).collect();
        respaldo[ajuste.id] = json!({
            "fecha": api_common::marca_local(),
            "entradas": entradas,
        });
        if !guardar_respaldo_tweaks(&respaldo) {
            return (
                false,
                "No se pudo escribir el respaldo (dstforge_tweaks_backup.json); no se modificó nada"
                    .to_string(),
            );
        }
    }
    // 2) Solo ahora se aplica el cambio.
    let mut errores = Vec::new();
    for objetivo in ajuste.objetivos {
        let (ok, mensaje) = aplicar_objetivo(objetivo, activar);
        if !ok {
            errores.push(mensaje);
        }
    }
    let marca = api_common::marca_local();
    if !errores.is_empty() {
        let joined = errores.join("; ");
        let joined: String = joined.chars().take(300).collect();
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Tweaks ==="),
            format!("[{marca}] FALLO | {} | {joined}", ajuste.id),
        ]);
        return (false, errores.join("; "));
    }
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Tweaks ==="),
        format!(
            "[{marca}] {} | {} | {}",
            if activar { "ACTIVADO" } else { "DESACTIVADO" },
            ajuste.id,
            ajuste.titulo
        ),
    ]);
    match ajuste.requiere_reinicio {
        Some("sistema") => (
            true,
            "Ajuste aplicado. REQUIERE REINICIAR EL EQUIPO para que surta efecto.".to_string(),
        ),
        Some("explorer") => (
            true,
            "Ajuste aplicado. Reinicia el Explorador de Windows (explorer.exe) para que surta efecto."
                .to_string(),
        ),
        _ => (
            true,
            format!(
                "Ajuste «{}» {}",
                ajuste.titulo,
                if activar { "activado" } else { "desactivado" }
            ),
        ),
    }
}

/// Restaura TODOS los ajustes respaldados a su estado original exacto.
///
/// Recorre dstforge_tweaks_backup.json y devuelve cada objetivo al valor, tipo y
/// existencia originales: los valores/claves que NO existían antes se eliminan.
/// El respaldo se conserva como registro del estado original. Devuelve
/// `(ok, mensaje)`.
pub(crate) fn restaurar_todo() -> (bool, String) {
    let respaldo = leer_respaldo_tweaks();
    if !respaldo.is_object() || respaldo.as_object().map_or(true, |o| o.is_empty()) {
        return (true, "No hay ajustes respaldados que restaurar".to_string());
    }
    let Some(obj) = respaldo.as_object() else {
        return (true, "No hay ajustes respaldados que restaurar".to_string());
    };
    let mut restaurados = Vec::new();
    let mut pendientes_hklm: Vec<String> = Vec::new();
    let mut errores = Vec::new();
    let admin = config::es_admin();
    for (id_ajuste, entrada) in obj {
        // v1.7.0: los respaldos con ids legacy (p. ej. «telemetria») se
        // traducen al id actual del catálogo antes de restaurar.
        let id_ajuste = id_desde_alias(id_ajuste);
        if !TWEAKS.iter().any(|t| t.id == id_ajuste) {
            continue;
        }
        let entradas = entrada.get("entradas").and_then(Value::as_array);
        let mut hklm_pendiente = false;
        for obj in entradas.into_iter().flatten() {
            if !obj.is_object() {
                continue;
            }
            let colmena = obj.get("colmena").and_then(Value::as_str).unwrap_or("HKCU");
            // v2.0.x: sin elevación las directivas HKLM no se pueden escribir;
            // se reportan como PENDIENTES y el resto (HKCU) se restaura igual.
            if !admin && colmena.eq_ignore_ascii_case("HKLM") {
                hklm_pendiente = true;
                continue;
            }
            let subclave = obj.get("subclave").and_then(Value::as_str).unwrap_or("");
            let nombre = obj.get("valor").and_then(Value::as_str).unwrap_or("");
            let tipo_nombre = obj
                .get("tipo_nombre")
                .or_else(|| obj.get("tipo"))
                .and_then(Value::as_str)
                .unwrap_or("REG_DWORD");
            let (ok, mensaje) = if obj.get("tipo").and_then(Value::as_str) == Some("CLAVE") {
                if obj.get("existia").and_then(Value::as_bool).unwrap_or(false) {
                    reg_escribir_clave_vacia(colmena, subclave)
                } else {
                    reg_eliminar_clave(colmena, subclave)
                }
            } else if obj.get("existia").and_then(Value::as_bool).unwrap_or(false) {
                reg_escribir_valor(
                    colmena,
                    subclave,
                    nombre,
                    tipo_nombre,
                    obj.get("valor_original").unwrap_or(&Value::Null),
                )
            } else {
                reg_borrar_valor(colmena, subclave, nombre)
            };
            if !ok {
                errores.push(mensaje);
            }
        }
        if hklm_pendiente {
            pendientes_hklm.push(id_ajuste.to_string());
        } else {
            restaurados.push(id_ajuste.to_string());
        }
    }
    let marca = api_common::marca_local();
    if !errores.is_empty() {
        let joined = errores.join("; ");
        let joined: String = joined.chars().take(300).collect();
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Tweaks ==="),
            format!("[{marca}] RESTAURACIÓN PARCIAL | {joined}"),
        ]);
        return (false, format!("Restauración parcial: {joined}"));
    }
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Tweaks ==="),
        format!(
            "[{marca}] RESTAURADOS {} ajuste(s): {}",
            restaurados.len(),
            restaurados.join(", ")
        ),
    ]);
    let mut mensaje = format!(
        "Valores originales restaurados en {} ajuste(s)",
        restaurados.len()
    );
    if !pendientes_hklm.is_empty() {
        // Aviso claro: sin elevación las directivas HKLM no se pueden tocar.
        mensaje.push_str(&format!(
            ". Pendientes de administrador (HKLM): {} — ejecuta DSTForge como administrador para restaurarlos también",
            pendientes_hklm.join(", ")
        ));
    }
    (true, mensaje)
}

// ---------------------------------------------------------------------------
// 4) Limpiador seguro de bloatware opcional (v1.7.0)
// ---------------------------------------------------------------------------
// Catálogo CERRADO de apps AppX que DSTForge puede desinstalar a petición del
// usuario. NUNCA se incluye nada crítico del sistema: Edge WebView2, la
// Microsoft Store, Seguridad de Windows ni la Calculadora están fuera por
// diseño y no pueden añadirse desde la API (400 si están fuera de aquí).
// La desinstalación es opcional y reversible: cualquier app puede
// reinstalarse desde la Microsoft Store.

/// Una app del catálogo cerrado: nombre del paquete AppX, nombre legible,
/// icono SVG embebido (servido en /static/icons/<icono>) e ID oficial del
/// producto en Microsoft Store para «Reinstalar». `store_id: None` = app
/// retirada de la Store (Bing News → Microsoft News/Start, Get Started y
/// People descontinuadas por Microsoft): no existe página de producto.
///
/// store_id verificados (winget search --source msstore + fichas de Store):
/// Copilot 9NHT9RB2F4HD · Clima/MSN Weather 9WZDNCRFJ3Q2 (paquete
/// Microsoft.BingWeather) · Solitaire 9WZDNCRFHWD2 · Clipchamp 9P1J8S7CCWWT ·
/// To Do 9NBLGGH5R558.
struct BloatwareApp {
    id: &'static str,
    nombre: &'static str,
    icono: &'static str,
    store_id: Option<&'static str>,
}

const BLOATWARE_APPX: [BloatwareApp; 8] = [
    BloatwareApp {
        id: "Microsoft.Copilot",
        nombre: "Copilot",
        icono: "Microsoft.Copilot.svg",
        store_id: Some("9NHT9RB2F4HD"),
    },
    BloatwareApp {
        id: "Microsoft.BingNews",
        nombre: "Bing News",
        icono: "Microsoft.BingNews.svg",
        store_id: None, // retirada: sustituida por Microsoft News/Start
    },
    BloatwareApp {
        id: "Microsoft.BingWeather",
        nombre: "Bing Weather (Clima)",
        icono: "Microsoft.BingWeather.svg",
        store_id: Some("9WZDNCRFJ3Q2"),
    },
    BloatwareApp {
        id: "Microsoft.Getstarted",
        nombre: "Get Started (Consejos)",
        icono: "Microsoft.Getstarted.svg",
        store_id: None, // descontinuada por Microsoft
    },
    BloatwareApp {
        id: "Microsoft.MicrosoftSolitaireCollection",
        nombre: "Microsoft Solitaire Collection",
        icono: "Microsoft.MicrosoftSolitaireCollection.svg",
        store_id: Some("9WZDNCRFHWD2"),
    },
    BloatwareApp {
        id: "Clipchamp.Clipchamp",
        nombre: "Clipchamp",
        icono: "Clipchamp.Clipchamp.svg",
        store_id: Some("9P1J8S7CCWWT"),
    },
    BloatwareApp {
        id: "Microsoft.People",
        nombre: "People (Contactos)",
        icono: "Microsoft.People.svg",
        store_id: None, // descontinuada por Microsoft
    },
    BloatwareApp {
        id: "Microsoft.Todos",
        nombre: "Microsoft To Do",
        icono: "Microsoft.Todos.svg",
        store_id: Some("9NBLGGH5R558"),
    },
];

/// True si el id está en el catálogo cerrado (whitelist de quitar/reinstalar).
fn es_bloatware_id(id: &str) -> bool {
    BLOATWARE_APPX.iter().any(|a| a.id == id)
}

/// Entrada del catálogo cerrado para un id (None si está fuera).
fn bloatware_app(id: &str) -> Option<&'static BloatwareApp> {
    BLOATWARE_APPX.iter().find(|a| a.id == id)
}

/// Copia serializable del catálogo (campo «catalogo» de GET /api/ajustes/bloatware).
/// v2.0.x: ordenada con el MISMO comparador natural que «Instalar apps
/// recomendadas» (letras A–Z primero; nombres que empiezan por dígito al
/// final), para que las teselas de bloatware y las de apps compartan criterio.
fn catalogo_bloatware_json() -> Value {
    let mut apps: Vec<Value> = BLOATWARE_APPX
        .iter()
        .map(|a| json!({
            "id": a.id,
            "nombre": a.nombre,
            "icono": a.icono,
            "store_id": a.store_id,
        }))
        .collect();
    apps.sort_by(|x, y| {
        crate::actualizaciones::orden_natural_nombres(
            x["nombre"].as_str().unwrap_or(""),
            y["nombre"].as_str().unwrap_or(""),
        )
    });
    json!(apps)
}

/// Timeout de la consulta Get-AppxPackage (misma cota que el resto de
/// consultas PowerShell del proyecto: el endpoint nunca se cuelga).
const TIMEOUT_BLOATWARE: Duration = Duration::from_secs(60);

/// Script PowerShell de listado: UNA sola llamada con Get-AppxPackage.
///
/// Recorre el catálogo cerrado y emite un JSON compacto con las apps
/// instaladas (`[{"Id":..., "Version":...}]`; lista vacía si ninguna lo
/// está). Los ids provienen de la constante BLOATWARE_APPX (nunca de la
/// entrada del usuario), por lo que el script no admite inyección.
fn script_listar_bloatware() -> String {
    let ids: Vec<String> = BLOATWARE_APPX
        .iter()
        .map(|a| format!("'{}'", a.id))
        .collect();
    format!(
        "$ErrorActionPreference='SilentlyContinue';\
$r=@();\
foreach($n in @({})){{\
$p=Get-AppxPackage -Name $n | Select-Object -First 1;\
if($p){{$r+=[pscustomobject]@{{Id=$n;Version=[string]$p.Version}}}};\
}};ConvertTo-Json -Compress -InputObject @($r)",
        ids.join(",")
    )
}

/// Apps del catálogo BLOATWARE_APPX instaladas en el equipo.
///
/// Ejecuta UN solo script PowerShell (`Get-AppxPackage`) y devuelve
/// `{"ok", "apps": [{"id", "version"}], "error", "mensaje"}`. Nunca lanza: un
/// fallo de PowerShell se reporta como ok=False con mensaje.
fn listar_bloatware_appx() -> Value {
    let (rc, out, err) = sistema::ps_script(&script_listar_bloatware(), TIMEOUT_BLOATWARE);
    if rc != 0 {
        let detalle = if !err.trim().is_empty() { err.clone() } else { out.clone() };
        let detalle: String = detalle.trim().chars().take(300).collect();
        let mensaje = if detalle.is_empty() {
            format!("Get-AppxPackage devolvió el código {rc}")
        } else {
            detalle
        };
        return json!({
            "ok": false, "apps": [], "error": "powershell_fallo",
            "codigo": rc, "mensaje": mensaje,
        });
    }
    let mut apps = Vec::new();
    if let Some(datos) = crate::api_common::extraer_json_lista(&out) {
        for obj in crate::api_common::a_lista(Some(&datos)) {
            let app_id = obj
                .get("Id")
                .or_else(|| obj.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            // Doble defensa: solo se listan ids del catálogo cerrado.
            if es_bloatware_id(&app_id) {
                let version = obj
                    .get("Version")
                    .or_else(|| obj.get("version"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                apps.push(json!({ "id": app_id, "version": version }));
            }
        }
    }
    apps.sort_by(|a, b| {
        a.get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(b.get("id").and_then(Value::as_str).unwrap_or(""))
    });
    json!({ "ok": true, "apps": apps, "error": Value::Null, "mensaje": Value::Null })
}

/// Desinstala UNA app del catálogo cerrado (Remove-AppxPackage).
///
/// 400 lógico fuera de catálogo: `app_id` DEBE estar en BLOATWARE_APPX (el
/// enrutador HTTP devuelve 400; aquí devuelve `(false, mensaje)`). La acción
/// real se audita en dstforge_log.txt. Devuelve `(ok, mensaje)`; nunca lanza.
fn desinstalar_bloatware_appx(app_id: &str) -> (bool, String) {
    let app_id = app_id.trim();
    if !es_bloatware_id(app_id) {
        let cortado: String = app_id.chars().take(80).collect();
        return (
            false,
            format!("Aplicación fuera del catálogo seguro de bloatware: {cortado}"),
        );
    }
    let marca = api_common::marca_local();
    // app_id procede de la constante BLOATWARE_APPX (caracteres seguros);
    // comillas simples escapadas por doble '' por si acaso.
    let nombre_ps = sistema::escapa_ps(app_id);
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue';\
$p=Get-AppxPackage -Name '{nombre_ps}' | Select-Object -First 1;\
if(-not $p){{'NO_INSTALADA';exit 0}};\
Remove-AppxPackage -Package $p.PackageFullName;\
if($?){{'OK'}}else{{'FALLO'}}"
    );
    let (rc, out, err) = sistema::ps_script(&script, TIMEOUT_BLOATWARE);
    if rc != 0 {
        let detalle: String = if !err.trim().is_empty() { err.clone() } else { out.clone() }
            .trim()
            .chars()
            .take(300)
            .collect();
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Bloatware ==="),
            format!("[{marca}] FALLO | quitar {app_id} | rc={rc} {detalle}"),
        ]);
        let mensaje = if detalle.is_empty() {
            format!("Remove-AppxPackage devolvió {rc}")
        } else {
            detalle
        };
        return (false, mensaje);
    }
    let texto = out.trim().to_string();
    if texto.contains("NO_INSTALADA") {
        return (true, format!("{app_id} no estaba instalada: nada que quitar."));
    }
    if texto.contains("FALLO") {
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Bloatware ==="),
            format!("[{marca}] FALLO | quitar {app_id} | Remove-AppxPackage"),
        ]);
        return (
            false,
            format!("Windows no pudo desinstalar {app_id} (puede requerir administrador)."),
        );
    }
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Bloatware ==="),
        format!("[{marca}] DESINSTALADO | quitar {app_id}"),
    ]);
    (
        true,
        format!(
            "Aplicación «{app_id}» desinstalada. Puede reinstalarla en cualquier momento desde la Microsoft Store."
        ),
    )
}

/// Timeout de la reinstalación vía winget (descarga + instalación AppX).
const TIMEOUT_BLOATWARE_REINSTALAR: Duration = Duration::from_secs(300);

/// Reinstala UNA app del catálogo cerrado. Cadena de recuperación:
/// 1. `winget install --id <id> --source msstore` (silencioso, sin shell).
/// 2. Fallback `Add-AppxPackage -Register` sobre el manifiesto del paquete
///    (útil si el paquete sigue aprovisionado en el equipo).
/// 3. Último recurso: `fallback_store_url` con la ficha oficial de Microsoft
///    Store (`ms-windows-store://pdp/?ProductId=<store_id>`); si la app está
///    retirada de la Store (`store_id: None`) se informa sin enlace.
///
/// Devuelve `(ok, mensaje, fallback_store_url)`; nunca lanza. 400 lógico
/// fuera de catálogo lo decide el handler con `es_bloatware_id`.
fn reinstalar_bloatware_appx(app_id: &str) -> (bool, String, Option<String>) {
    let app_id = app_id.trim();
    let app = match bloatware_app(app_id) {
        Some(a) => a,
        None => {
            let cortado: String = app_id.chars().take(80).collect();
            return (
                false,
                format!("Aplicación fuera del catálogo seguro de bloatware: {cortado}"),
                None,
            );
        }
    };
    let marca = api_common::marca_local();
    let url_store = app
        .store_id
        .map(|sid| format!("ms-windows-store://pdp/?ProductId={sid}"));

    // --- Paso 1: winget (id del paquete AppX, fuente msstore) ---------------
    if let Some(ruta) = crate::actualizaciones::winget_ruta() {
        let argv: Vec<String> = vec![
            "install".into(),
            "--id".into(),
            app_id.into(),
            "--source".into(),
            "msstore".into(),
            "-e".into(),
            "--accept-package-agreements".into(),
            "--accept-source-agreements".into(),
            "--silent".into(),
        ];
        let args: Vec<&str> = argv.iter().map(String::as_str).collect();
        let (rc, _out, _err) =
            red::ejecutar_proceso_publico(&ruta, &args, TIMEOUT_BLOATWARE_REINSTALAR);
        if rc == 0 {
            api_common::escribir_log(&[
                format!("=== Ajustes {marca} — Bloatware ==="),
                format!("[{marca}] REINSTALADO | winget {app_id}"),
            ]);
            return (
                true,
                format!("Aplicación «{}» reinstalada con winget.", app.nombre),
                None,
            );
        }
    }

    // --- Paso 2: Add-AppxPackage -Register (paquete aún aprovisionado) ------
    let nombre_ps = sistema::escapa_ps(app_id);
    let script = format!(
        "$ErrorActionPreference='Stop';\
 $p=Get-AppxPackage -AllUsers -Name '{nombre_ps}' | Select-Object -First 1;\
 if(-not $p){{'NO_PAQUETE';exit 0}};\
 Add-AppxPackage -Register \"$($p.InstallLocation)\\AppxManifest.xml\" -DisableDevelopmentMode;\
 if($?){{'OK'}}else{{'FALLO'}}"
    );
    let (rc, out, _err) = sistema::ps_script(&script, TIMEOUT_BLOATWARE);
    if rc == 0 && out.contains("OK") && !out.contains("FALLO") {
        api_common::escribir_log(&[
            format!("=== Ajustes {marca} — Bloatware ==="),
            format!("[{marca}] REINSTALADO | Add-AppxPackage -Register {app_id}"),
        ]);
        return (
            true,
            format!("Aplicación «{}» reinstalada con Add-AppxPackage.", app.nombre),
            None,
        );
    }

    // --- Paso 3: ficha oficial de la Store ----------------------------------
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Bloatware ==="),
        format!("[{marca}] FALLBACK_STORE | reinstalar {app_id}"),
    ]);
    let mensaje = match &url_store {
        Some(_) => format!(
            "No se pudo reinstalar «{}» automáticamente. Ábrala desde la ficha oficial de Microsoft Store.",
            app.nombre
        ),
        None => format!(
            "«{}» está retirada de Microsoft Store y no puede reinstalarse automáticamente. Considere una alternativa equivalente (p. ej. Microsoft News para Bing News).",
            app.nombre
        ),
    };
    (false, mensaje, url_store)
}

// ---------------------------------------------------------------------------
// 5) Estado agregado de la pestaña (GET /api/ajustes/estado)
// ---------------------------------------------------------------------------

/// Estado completo de la pestaña: energía + arranque + tweaks.
///
/// El campo «admin» lo añade el handler con `config::es_admin()`. Nunca lanza:
/// cada bloque tolera su propio fallo.
fn estado_ajustes() -> Value {
    json!({
        "energia": listar_planes_energia(),
        "hibernacion": estado_hibernacion(),
        "inicio_rapido": leer_inicio_rapido(),
        "tweaks": estado_tweaks(),
    })
}

// ---------------------------------------------------------------------------
// Handlers HTTP (contratos exactos de AAL/limpieza.py + static/app.js)
// ---------------------------------------------------------------------------

/// `GET /api/ajustes/estado`: estado agregado (energía + hibernación + inicio
/// rápido + tweaks) más «admin» para avisar de los ajustes que requieren
/// elevación.
pub async fn api_estado() -> Response {
    match api_common::bloqueante(estado_ajustes).await {
        Ok(mut estado) => {
            estado["ok"] = json!(true);
            estado["admin"] = json!(config::es_admin());
            api_common::json_resp(estado)
        }
        Err(e) => api_common::json_error(500, &format!("No se pudo consultar el estado: {e}")),
    }
}

/// `POST /api/ajustes/energia/plan` `{guid}`: activa un plan de energía. El
/// GUID se valida con regex estricta de UUID ANTES de tocar powercfg (400 si
/// es inválido: nunca se pasa texto arbitrario al subproceso).
pub async fn api_energia_plan(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let guid = valor
        .get("guid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !api_common::es_guid(&guid) {
        // v2.2 lote 7: código estructurado (`be_plan_guid_invalido`).
        return api_common::json_error_codigo(400, "plan_guid_invalido", "GUID de plan de energía no válido");
    }
    match api_common::bloqueante(move || activar_plan_guid(&guid)).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo activar el plan: {e}")),
    }
}

/// `POST /api/ajustes/energia/desbloquear_maximo`: añade el plan «Máximo
/// rendimiento» (Ultimate Performance) solo si aún no existe en powercfg /list.
pub async fn api_energia_desbloquear(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    match api_common::bloqueante(desbloquear_maximo_rendimiento).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo desbloquear el plan: {e}")),
    }
}

/// `POST /api/ajustes/energia/hibernacion` `{habilitar}`: habilita/deshabilita
/// la hibernación (powercfg /h on|off).
pub async fn api_energia_hibernacion(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let habilitar = match valor.get("habilitar") {
        Some(v) if v.is_boolean() => v.as_bool().unwrap_or(false),
        _ => {
            return api_common::json_error(
                400,
                "Falta o no es válido el campo «habilitar» (true/false)",
            )
        }
    };
    match api_common::bloqueante(move || cambiar_hibernacion(habilitar)).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo cambiar la hibernación: {e}")),
    }
}

/// `POST /api/ajustes/energia/inicio_rapido` `{valor}`: conmuta el inicio
/// rápido (HiberbootEnabled = 0/1) del Registro.
pub async fn api_energia_inicio_rapido(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let Some(v) = valor.get("valor").and_then(Value::as_i64) else {
        return api_common::json_error(
            400,
            "Falta o no es válido el campo «valor» (0/1)",
        );
    };
    if v != 0 && v != 1 {
        // v2.2 lote 7: código estructurado (`be_valor_binario_invalido`).
        return api_common::json_error_codigo(400, "valor_binario_invalido", "El valor debe ser 0 o 1");
    }
    match api_common::bloqueante(move || cambiar_inicio_rapido(v)).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo cambiar el inicio rápido: {e}")),
    }
}

/// `GET /api/ajustes/restauracion`: puntos de restauración existentes + espacio
/// de Protección del sistema (Get-ComputerRestorePoint + vssadmin).
pub async fn api_restauracion() -> Response {
    match api_common::bloqueante(listar_puntos_restauracion).await {
        Ok(mut resultado) => {
            resultado["admin"] = json!(config::es_admin());
            api_common::json_resp(resultado)
        }
        Err(e) => api_common::json_error(500, &format!("No se pudo listar la restauración: {e}")),
    }
}

/// `POST /api/ajustes/restauracion/crear` `{descripcion?}`: crea un punto de
/// restauración en un hilo (descripción opcional saneada); el frontend sondea
/// GET /api/ajustes/restauracion/estado.
pub async fn api_restauracion_crear(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    // MEN-02: chequeo temprano de administrador, igual que en
    // `api_punto_restauracion`: sin elevación no se lanza el hilo (Checkpoint-Computer
    // exige admin) y el 403 llega estructurado con `codigo: "requiere_admin"`.
    if !config::es_admin() {
        return api_common::json_error_codigo(
            403,
            "requiere_admin",
            "Crear un punto de restauración requiere privilegios de administrador. Ejecuta DSTForge como administrador.",
        );
    }
    let valor = api_common::cuerpo_json(&body);
    let descripcion = valor
        .get("descripcion")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let (ok, codigo, mensaje) = iniciar_crear_punto(&descripcion);
    api_common::json_resp_codigo(
        codigo,
        json!({
            "ok": ok,
            "mensaje": mensaje,
            "error": if ok { Value::Null } else { json!(mensaje) },
        }),
    )
}

/// `GET /api/ajustes/restauracion/estado`: estado de la creación asíncrona de
/// puntos (no bloquea).
pub async fn api_restauracion_estado() -> Response {
    api_common::json_resp(json!({ "ok": true, "estado": estado_crear_punto() }))
}

/// `POST /api/ajustes/punto_restauracion`: atajo de 1 clic para crear el punto
/// «DSTForge Respaldo» (Checkpoint-Computer / MODIFY_SETTINGS, con timeout y
/// traducción de errores típicos ya cubierta por `iniciar_crear_punto`).
///
/// CHECKPOINT COMPLETO exige elevación: 403 claro si no hay administrador.
/// El frontend sondea GET /api/ajustes/restauracion/estado como siempre.
pub async fn api_punto_restauracion(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    if !config::es_admin() {
        return api_common::json_error_codigo(
            403,
            "requiere_admin",
            "Crear un punto de restauración requiere privilegios de administrador. Ejecuta DSTForge como administrador.",
        );
    }
    let (ok, codigo, mensaje) = api_common::bloqueante(|| iniciar_crear_punto("DSTForge Respaldo"))
        .await
        .unwrap_or((false, 500, "No se pudo iniciar la creación".to_string()));
    api_common::json_resp_codigo(
        codigo,
        json!({
            "ok": ok,
            "mensaje": mensaje,
            "error": if ok { Value::Null } else { json!(mensaje) },
        }),
    )
}

/// `POST /api/ajustes/tweaks/toggle` `{id, activar}`: activa/desactiva un
/// ajuste del catálogo cerrado; el primer cambio respalda el estado original
/// exacto en dstforge_tweaks_backup.json (escritura atómica).
pub async fn api_tweaks_toggle(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let tweak_id = valor
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !TWEAKS.iter().any(|t| t.id == tweak_id) {
        let cortado: String = tweak_id.chars().take(80).collect();
        // v2.2 lote 7: código + parámetro estructurados (`be_ajuste_desconocido`).
        return api_common::json_error_codigo_params(
            400,
            "ajuste_desconocido",
            &format!("Ajuste desconocido: {cortado}"),
            json!({ "id": cortado }),
        );
    }
    // v2.0.x: SOLO los tweaks con objetivos HKLM (telemetría, HAGS, historial
    // de actividad) exigen elevación. Los tweaks de solo-HKCU se aplican sin
    // administrador: no hay ningún gate global de es_admin() aquí.
    // El 403 lleva `codigo: "requiere_admin"` para que el frontend distinga
    // este caso de un `origen_bloqueado` de seguridad_post.
    if tweak_requiere_admin(&tweak_id) && !config::es_admin() {
        return api_common::json_error_codigo(
            403,
            "requiere_admin",
            "Este ajuste escribe directivas en HKLM y requiere privilegios de administrador; los ajustes de usuario (HKCU) se aplican sin elevación.",
        );
    }
    let activar = match valor.get("activar") {
        Some(v) if v.is_boolean() => v.as_bool().unwrap_or(false),
        _ => {
            return api_common::json_error(
                400,
                "Falta o no es válido el campo «activar» (true/false)",
            )
        }
    };
    match api_common::bloqueante(move || toggle_tweak(&tweak_id, activar)).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo aplicar el ajuste: {e}")),
    }
}

/// `POST /api/ajustes/tweaks/restaurar_todo`: devuelve TODOS los tweaks a su
/// estado original exacto (según dstforge_tweaks_backup.json): elimina
/// valores/claves que no existían antes del primer cambio.
pub async fn api_tweaks_restaurar_todo(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    match api_common::bloqueante(restaurar_todo).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo restaurar: {e}")),
    }
}

// ---------------------------------------------------------------------------
// v2.3: perfiles reversibles de 1 clic (catálogo CERRADO sobre TWEAKS)
// ---------------------------------------------------------------------------
// Criterio de diseño: cada perfil solo FIJA estados explícitos de tweaks del
// catálogo (nunca toca los no listados, así aplicar un perfil jamás fuerza
// un rechazo no deseado); cada cambio pasa por `toggle_tweak`, que respalda
// el estado original exacto antes del primer cambio, de modo que
// «Restaurar todo» (dstforge_tweaks_backup.json) revierte el perfil entero.
// Criterio documentado para «gaming»: NO se toca `desactivar_copilot` —
// ocultar Copilot es una decisión personal ajena al rendimiento y fijarlo a
// false escribiría un valor que quizá no existía. «equilibrado» es el perfil
// suave: 100% HKCU, sin admin, sin tocar HAGS, efectos visuales ni Copilot.

/// Un cambio de perfil: id del tweak (debe existir en TWEAKS) + estado a fijar.
struct CambioPerfil {
    id: &'static str,
    activar: bool,
}

/// Perfil rápido: conjunto cerrado de cambios aplicables con un clic.
/// Las etiquetas viven en el frontend (claves i18n ES/EN) para mantener la
/// paridad exacta de la interfaz.
struct Perfil {
    id: &'static str,
    nombre_i18n: &'static str,
    descripcion_i18n: &'static str,
    cambios: &'static [CambioPerfil],
}

/// Catálogo CERRADO de perfiles (solo ids válidos de TWEAKS).
const PERFILES: &[Perfil] = &[
    Perfil {
        id: "gaming",
        nombre_i18n: "perfil_gaming",
        descripcion_i18n: "perfil_gaming_desc",
        cambios: &[
            CambioPerfil { id: "modo_juego", activar: true },
            CambioPerfil { id: "hags", activar: true },
            CambioPerfil { id: "reducir_efectos_visuales", activar: true },
            CambioPerfil { id: "sugerencias_inicio", activar: true },
            CambioPerfil { id: "sin_publicidad_inicio", activar: true },
            CambioPerfil { id: "busqueda_web", activar: true },
        ],
    },
    Perfil {
        id: "privacidad",
        nombre_i18n: "perfil_privacidad",
        descripcion_i18n: "perfil_privacidad_desc",
        cambios: &[
            CambioPerfil { id: "telemetria_basica", activar: true },
            CambioPerfil { id: "busqueda_web", activar: true },
            CambioPerfil { id: "sugerencias_inicio", activar: true },
            CambioPerfil { id: "sin_publicidad_inicio", activar: true },
            CambioPerfil { id: "sin_historial_actividad", activar: true },
            CambioPerfil { id: "desactivar_copilot", activar: true },
            CambioPerfil { id: "desactivar_recall", activar: true },
        ],
    },
    // Perfil suave: 100% HKCU (sin admin), sin tocar HAGS, efectos visuales
    // ni Copilot (criterio documentado arriba).
    Perfil {
        id: "equilibrado",
        nombre_i18n: "perfil_equilibrado",
        descripcion_i18n: "perfil_equilibrado_desc",
        cambios: &[
            CambioPerfil { id: "modo_juego", activar: true },
            CambioPerfil { id: "busqueda_web", activar: true },
            CambioPerfil { id: "sugerencias_inicio", activar: true },
            CambioPerfil { id: "sin_publicidad_inicio", activar: true },
        ],
    },
];

/// `GET /api/ajustes/perfiles`: catálogo de perfiles con sus cambios, cuáles
/// requieren admin y cuántos ajustes ya están activos (según estado actual).
pub async fn api_ajustes_perfiles() -> Response {
    let estado = match api_common::bloqueante(estado_tweaks).await {
        Ok(v) => v,
        Err(e) => {
            return api_common::json_error(500, &format!("No se pudo leer el estado de los ajustes: {e}"));
        }
    };
    let admin = config::es_admin();
    let perfiles: Vec<Value> = PERFILES
        .iter()
        .map(|perfil| {
            let mut ajustes = Vec::new();
            let mut ya_activos = 0usize;
            let mut requieren_admin = 0usize;
            for cambio in perfil.cambios {
                let activo_actual = estado
                    .iter()
                    .find(|t| t.get("id").and_then(Value::as_str) == Some(cambio.id))
                    .and_then(|t| t.get("activado").and_then(Value::as_bool))
                    .unwrap_or(false);
                if activo_actual {
                    ya_activos += 1;
                }
                let req_admin = tweak_requiere_admin(cambio.id);
                if req_admin {
                    requieren_admin += 1;
                }
                ajustes.push(json!({
                    "id": cambio.id,
                    "activar": cambio.activar,
                    "requiere_admin": req_admin,
                    "activo_actual": activo_actual,
                }));
            }
            json!({
                "id": perfil.id,
                "nombre_i18n": perfil.nombre_i18n,
                "descripcion_i18n": perfil.descripcion_i18n,
                "ajustes": ajustes,
                "total": perfil.cambios.len(),
                "requieren_admin": requieren_admin,
                "ya_activos": ya_activos,
            })
        })
        .collect();
    api_common::json_resp(json!({
        "ok": true,
        "perfiles": perfiles,
        "admin": admin,
        // Reversibilidad: «Restaurar todo» revierte cualquier perfil aplicado
        // desde dstforge_tweaks_backup.json.
        "reversible": true,
    }))
}

/// `POST /api/ajustes/perfiles/aplicar` `{id}`: aplica el perfil vía
/// `toggle_tweak` (respaldo automático por tweak). Los tweaks que exigen
/// admin sin elevación se OMITEN (omitidos_admin con aviso) sin bloquear el
/// resto del perfil. Perfil inexistente → 400.
pub async fn api_ajustes_perfiles_aplicar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let perfil_id = valor
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let Some(perfil) = PERFILES.iter().find(|p| p.id == perfil_id) else {
        let cortado: String = perfil_id.chars().take(80).collect();
        // v2.2 lote 7: código + parámetro estructurados (`be_perfil_desconocido`).
        return api_common::json_error_codigo_params(
            400,
            "perfil_desconocido",
            &format!("Perfil desconocido: {cortado}"),
            json!({ "id": cortado }),
        );
    };
    let admin = config::es_admin();
    let cambios: Vec<(&str, bool)> = perfil
        .cambios
        .iter()
        .map(|c| (c.id, c.activar))
        .collect();
    let (aplicados, omitidos_admin, errores) =
        match api_common::bloqueante(move || {
            let mut aplicados = 0usize;
            let mut omitidos: Vec<String> = Vec::new();
            let mut errs: Vec<String> = Vec::new();
            for (id, activar) in cambios {
                if tweak_requiere_admin(id) && !admin {
                    omitidos.push(id.to_string());
                    continue;
                }
                let (ok, mensaje) = toggle_tweak(id, activar);
                if ok {
                    aplicados += 1;
                } else {
                    errs.push(format!("{id}: {mensaje}"));
                }
            }
            (aplicados, omitidos, errs)
        })
        .await
        {
            Ok(r) => r,
            Err(e) => (0, Vec::new(), vec![format!("No se pudo aplicar el perfil: {e}")]),
        };
    let mut mensaje = format!("Perfil «{perfil_id}» aplicado ({aplicados} ajustes).");
    if !omitidos_admin.is_empty() {
        mensaje.push_str(&format!(
            " Omitidos por falta de administrador: {} (ejecuta DSTForge como administrador para aplicarlos).",
            omitidos_admin.join(", ")
        ));
    }
    if !errores.is_empty() {
        mensaje.push_str(&format!(" Errores: {}", errores.join("; ")));
    }
    let marca = api_common::marca_local();
    api_common::escribir_log(&[
        format!("=== Ajustes {marca} — Perfiles ==="),
        format!(
            "[{marca}] {} | {} | aplicados={aplicados} omitidos_admin={}",
            if errores.is_empty() { "PERFIL" } else { "PERFIL_CON_ERRORES" },
            perfil_id,
            omitidos_admin.len()
        ),
    ]);
    api_common::json_resp(json!({
        "ok": errores.is_empty(),
        "perfil": perfil_id,
        "aplicados": aplicados,
        "omitidos_admin": omitidos_admin,
        "errores": errores,
        "mensaje": mensaje,
    }))
}

// ---------------------------------------------------------------------------
// v2.3: exportar/importar configuración (.json) versionado
// ---------------------------------------------------------------------------
// Formato versionado y ESTRICTO: solo se acepta `schema_version == 1`, el
// cuerpo se acota en tamaño y los tweaks deben ser ids del catálogo CERRADO
// TWEAKS con valores booleanos. Los tweaks se aplican vía `toggle_tweak`
// (respeta el respaldo automático previo); los que exigen HKLM se OMITEN
// (no fallan el lote) cuando la instancia no está elevada.

/// Versión del formato de configuración exportado (la importación solo
/// acepta esta; cualquier otra versión se rechaza con 400).
const CONFIG_SCHEMA_VERSION: i64 = 1;

/// Tamaño máximo del cuerpo de importación (2 MiB): sobra para
/// preferencias + tweaks + historial y acota cuerpos enormes.
const CONFIG_IMPORT_MAX_BYTES: usize = 2 * 1024 * 1024;

/// Construye el JSON de exportación versionado (PURA y testeable):
/// `{schema_version, app, exportado_en, ui_prefs, tweaks, historial}`.
/// `tweaks` es un mapa `id -> bool` SOLO con ids del catálogo cerrado
/// (según lo que devuelve `estado_tweaks()`); `historial` pasa tal cual
/// (None → null, solo lectura del archivo existente).
fn construir_config_export(
    prefs: &Value,
    estado: &[Value],
    historial: Option<&Value>,
    exportado_en: &str,
) -> Value {
    let mut tweaks = serde_json::Map::new();
    for tw in estado {
        let id = tw.get("id").and_then(Value::as_str).unwrap_or("");
        let activado = tw.get("activado").and_then(Value::as_bool);
        if let (Some(activado), true) = (activado, TWEAKS.iter().any(|t| t.id == id)) {
            tweaks.insert(id.to_string(), json!(activado));
        }
    }
    json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "app": "dstforge",
        "exportado_en": exportado_en,
        "ui_prefs": prefs,
        "tweaks": tweaks,
        "historial": historial.cloned().unwrap_or(Value::Null),
    })
}

/// Plan de importación resultante de la validación estricta (PURA y
/// testeable): solo contiene las secciones que los flags activan.
struct PlanImport {
    /// Objeto `ui_prefs` validado contra el catálogo estricto de UiPrefs.
    ui_prefs: Option<Value>,
    /// Pares (id, activar) ya filtrados contra el catálogo cerrado TWEAKS.
    tweaks: Vec<(String, bool)>,
    /// Contenido de historial a persistir (array u objeto).
    historial: Option<Value>,
}

/// Valida estrictamente el cuerpo de importación: `schema_version` debe ser
/// 1, los flags `aplicar_ui_prefs`/`aplicar_tweaks`/`aplicar_historial` son
/// booleanos opcionales (defaults true/true/FALSE: el historial NO se pisa
/// sin querer), cada clave de `tweaks` debe existir en TWEAKS con valor bool
/// y `ui_prefs` se valida con el validador estricto de `ui_prefs::actualizar`.
/// Cualquier fallo devuelve `Err(mensaje)` que el handler traduce a 400.
fn validar_config_import(valor: &Value) -> Result<PlanImport, String> {
    let obj = valor
        .as_object()
        .ok_or("El cuerpo debe ser un objeto JSON de configuración versionado")?;
    match obj.get("schema_version").and_then(Value::as_i64) {
        Some(CONFIG_SCHEMA_VERSION) => {}
        _ => return Err("schema_version debe ser 1".to_string()),
    }
    // Flags opcionales: presentes deben ser bool; ausentes usan defaults.
    let flag = |nombre: &str, por_defecto: bool| -> Result<bool, String> {
        match obj.get(nombre) {
            None => Ok(por_defecto),
            Some(v) if v.is_boolean() => Ok(v.as_bool().unwrap_or(por_defecto)),
            Some(_) => Err(format!("{nombre} debe ser true o false")),
        }
    };
    let aplicar_ui = flag("aplicar_ui_prefs", true)?;
    let aplicar_tw = flag("aplicar_tweaks", true)?;
    let aplicar_hist = flag("aplicar_historial", false)?;

    let mut ui_prefs = None;
    if aplicar_ui {
        if let Some(vp) = obj.get("ui_prefs") {
            // Validación estricta reutilizando el validador de
            // ui_prefs::actualizar sobre un borrador (no se muta el real).
            let mut scratch = crate::ui_prefs::UiPrefs::default();
            crate::ui_prefs::actualizar(&mut scratch, vp)?;
            ui_prefs = Some(vp.clone());
        }
    }
    let mut tweaks = Vec::new();
    if aplicar_tw {
        if let Some(vt) = obj.get("tweaks") {
            let mapa = vt.as_object().ok_or("«tweaks» debe ser un objeto {id: bool}")?;
            for (id, v) in mapa {
                if !TWEAKS.iter().any(|t| t.id == id.as_str()) {
                    let cortado: String = id.chars().take(80).collect();
                    return Err(format!("Ajuste desconocido: {cortado}"));
                }
                match v.as_bool() {
                    Some(b) => tweaks.push((id.clone(), b)),
                    None => return Err(format!("El valor de «{id}» debe ser true o false")),
                }
            }
        }
    }
    let mut historial = None;
    if aplicar_hist {
        if let Some(vh) = obj.get("historial") {
            if vh.is_array() || vh.is_object() {
                historial = Some(vh.clone());
            } else if !vh.is_null() {
                return Err("«historial» debe ser un array u objeto".to_string());
            }
        }
    }
    Ok(PlanImport {
        ui_prefs,
        tweaks,
        historial,
    })
}

/// `GET /api/config/exportar`: configuración versionada (solo lectura):
/// las 6 preferencias de interfaz, el mapa `id -> bool` de los tweaks del
/// catálogo según su estado actual y el contenido de dstforge_history.json
/// (null si no existe). Nunca escribe nada.
pub async fn api_config_exportar() -> Response {
    let prefs = serde_json::to_value(crate::ui_prefs::cargar()).unwrap_or_else(|_| json!({}));
    let estado = match api_common::bloqueante(estado_tweaks).await {
        Ok(v) => v,
        Err(e) => {
            return api_common::json_error(500, &format!("No se pudo leer el estado de los ajustes: {e}"));
        }
    };
    // Historial: solo lectura del archivo crudo (null si ausente/corrupto).
    let historial = std::fs::read_to_string(config::ruta_historial())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    api_common::json_resp(construir_config_export(
        &prefs,
        &estado,
        historial.as_ref(),
        &api_common::marca_local(),
    ))
}

/// `POST /api/config/importar`: aplica la configuración versionada según los
/// flags del cuerpo (`aplicar_ui_prefs`/`aplicar_tweaks`/`aplicar_historial`,
/// defaults true/true/false). Los tweaks se aplican vía `toggle_tweak`
/// (respecta el respaldo automático); los que requieren admin sin elevación
/// se OMITEN y se reportan en `omitidos_admin` (el resto del lote sigue).
/// Devuelve `{ok, ui_prefs_aplicado, tweaks_aplicados, tweaks_omitidos_admin,
/// errores, historial_importado}`.
pub async fn api_config_importar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    if body.len() > CONFIG_IMPORT_MAX_BYTES {
        return api_common::json_error(
            400,
            "La configuración supera el tamaño máximo permitido (2 MiB)",
        );
    }
    let valor: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        // v2.2 lote 7: código estructurado (`be_json_invalido`).
        Err(_) => {
            return api_common::json_error_codigo(400, "json_invalido", "El cuerpo debe ser un JSON válido")
        }
    };
    let plan = match validar_config_import(&valor) {
        Ok(p) => p,
        Err(mensaje) => return api_common::json_error(400, &mensaje),
    };

    // Preferencias de interfaz: validación estricta ya hecha; se aplican y
    // persisten de forma atómica (escritura rápida, sin PowerShell).
    let mut ui_prefs_aplicado = false;
    if let Some(vp) = &plan.ui_prefs {
        let mut prefs = crate::ui_prefs::cargar();
        if crate::ui_prefs::actualizar(&mut prefs, vp).is_ok()
            && crate::ui_prefs::guardar(&prefs).is_ok()
        {
            ui_prefs_aplicado = true;
        }
    }

    // Tweaks en hilo de trabajo (cada toggle lanza PowerShell y respalda).
    // Sin elevación los tweaks HKLM se OMITEN (no fallan el lote).
    let admin = config::es_admin();
    let (tweaks_aplicados, tweaks_omitidos_admin, errores) =
        match api_common::bloqueante(move || {
            let mut aplicados = 0usize;
            let mut omitidos: Vec<String> = Vec::new();
            let mut errs: Vec<String> = Vec::new();
            for (id, activar) in plan.tweaks {
                if tweak_requiere_admin(&id) && !admin {
                    omitidos.push(id);
                    continue;
                }
                let (ok, mensaje) = toggle_tweak(&id, activar);
                if ok {
                    aplicados += 1;
                } else {
                    errs.push(format!("{id}: {mensaje}"));
                }
            }
            (aplicados, omitidos, errs)
        })
        .await
        {
            Ok(r) => r,
            Err(e) => (0, Vec::new(), vec![format!("No se pudieron aplicar los tweaks: {e}")]),
        };

    let historial_importado = match plan.historial {
        Some(h) => sistema::escribir_json_atomico(&config::ruta_historial(), &h),
        None => false,
    };

    api_common::json_resp(json!({
        "ok": errores.is_empty(),
        "ui_prefs_aplicado": ui_prefs_aplicado,
        "tweaks_aplicados": tweaks_aplicados,
        "tweaks_omitidos_admin": tweaks_omitidos_admin,
        "errores": errores,
        "historial_importado": historial_importado,
    }))
}

/// `GET /api/ajustes/bloatware`: lista las apps del catálogo CERRADO
/// BLOATWARE_APPX instaladas en el equipo (una sola llamada PowerShell con
/// Get-AppxPackage). Solo lectura: no desinstala nada; «catalogo» informa al
/// frontend del catálogo completo.
pub async fn api_bloatware() -> Response {
    match api_common::bloqueante(listar_bloatware_appx).await {
        Ok(mut resultado) => {
            resultado["catalogo"] = catalogo_bloatware_json();
            api_common::json_resp(resultado)
        }
        Err(e) => api_common::json_error(500, &format!("No se pudo listar el bloatware: {e}")),
    }
}

/// `POST /api/ajustes/bloatware/quitar` `{id}`: desinstala UNA app del catálogo
/// CERRADO (Remove-AppxPackage). 400 si el id está fuera del catálogo: nunca
/// se ejecuta nada arbitrario.
pub async fn api_bloatware_quitar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let app_id = valor
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !es_bloatware_id(&app_id) {
        let cortado: String = app_id.chars().take(80).collect();
        return api_common::json_resp_codigo(
            400,
            json!({
                "error": format!("Aplicación fuera del catálogo seguro de bloatware: {cortado}"),
                "catalogo": catalogo_bloatware_json(),
            }),
        );
    }
    match api_common::bloqueante(move || desinstalar_bloatware_appx(&app_id)).await {
        Ok((ok, mensaje)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
                // AAL respeta config.DRY_RUN; en Rust no existe modo simulación.
                "simulado": false,
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo desinstalar: {e}")),
    }
}

/// `POST /api/ajustes/bloatware/reinstalar` `{id}`: reinstala UNA app del
/// catálogo CERRADO (winget → Add-AppxPackage -Register → ficha de Store).
/// 400 si el id está fuera del catálogo: nunca se ejecuta nada arbitrario.
/// En 200/500 incluye `fallback_store_url` (ficha oficial `ms-windows-store://`
/// o null si la app está retirada de la Store).
pub async fn api_bloatware_reinstalar(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let app_id = valor
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !es_bloatware_id(&app_id) {
        let cortado: String = app_id.chars().take(80).collect();
        return api_common::json_resp_codigo(
            400,
            json!({
                "error": format!("Aplicación fuera del catálogo seguro de bloatware: {cortado}"),
                "catalogo": catalogo_bloatware_json(),
            }),
        );
    }
    match api_common::bloqueante(move || reinstalar_bloatware_appx(&app_id)).await {
        Ok((ok, mensaje, fallback)) => api_common::json_resp_codigo(
            if ok { 200 } else { 500 },
            json!({
                "ok": ok,
                "mensaje": mensaje,
                "error": if ok { Value::Null } else { json!(mensaje) },
                "fallback_store_url": fallback,
            }),
        ),
        Err(e) => api_common::json_error(500, &format!("No se pudo reinstalar: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Pruebas unitarias
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    // -- powercfg /list ------------------------------------------------------

    #[test]
    fn powercfg_es_activo_marcador_parentesis() {
        let texto = "\n\
Esquema de energía GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Equilibrado) (*)\n\
Esquema de energía GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Alto rendimiento)\n";
        let planes = parsear_powercfg_list(texto);
        assert_eq!(planes.len(), 2);
        assert_eq!(planes[0]["guid"], "381b4222-f694-41f0-9685-ff5bb260df2e");
        assert_eq!(planes[0]["nombre"], "Equilibrado");
        assert_eq!(planes[0]["activo"], true);
        assert_eq!(planes[1]["nombre"], "Alto rendimiento");
        assert_eq!(planes[1]["activo"], false);
    }

    #[test]
    fn powercfg_en_asterisco_fuera_parentesis() {
        // EN real: «(Ultimate Performance) *» con el asterisco AL FINAL.
        let texto = "Power Scheme GUID: 6010a62b-1245-4f11-9c2f-2a1f7f5f5d3f  (Ultimate Performance) *\n";
        let planes = parsear_powercfg_list(texto);
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0]["nombre"], "Ultimate Performance");
        assert_eq!(planes[0]["activo"], true);
        // GUID normalizado a minúsculas.
        assert_eq!(
            planes[0]["guid"],
            "6010a62b-1245-4f11-9c2f-2a1f7f5f5d3f"
        );
    }

    #[test]
    fn powercfg_formato_clastico_asterisco_inicial() {
        let texto = "* Esquema de energía GUID: 381b4222-f694-41f0-9685-ff5bb260df2e (Equilibrado)\n";
        let planes = parsear_powercfg_list(texto);
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0]["activo"], true);
        assert_eq!(planes[0]["nombre"], "Equilibrado");
    }

    #[test]
    fn powercfg_marcadores_no_son_nombres() {
        // «(Active)»/«(Activo)»/«(Activa)» son marcadores: el nombre real es
        // el primer paréntesis que NO sea marcador.
        let texto = "Power Scheme GUID: aaaa1111-bbbb-2222-cccc-333344445555 (Activo) (Mi plan)\n";
        let planes = parsear_powercfg_list(texto);
        assert_eq!(planes[0]["nombre"], "Mi plan");
    }

    #[test]
    fn powercfg_guid_mayusculas_se_normaliza() {
        let texto = "Esquema de energía GUID: 381B4222-F694-41F0-9685-FF5BB260DF2E  (Equilibrado)\n";
        let planes = parsear_powercfg_list(texto);
        assert_eq!(planes[0]["guid"], "381b4222-f694-41f0-9685-ff5bb260df2e");
    }

    #[test]
    fn powercfg_sin_guid_lineas_ignoradas() {
        let texto = "Ningún esquema aquí\notra línea suelta\n";
        assert!(parsear_powercfg_list(texto).is_empty());
    }

    // -- GUID estricto -------------------------------------------------------

    #[test]
    fn guid_estricto_acepta_y_rechaza() {
        assert!(api_common::es_guid("e9a42b02-d5df-448d-aa00-03f14749eb61"));
        assert!(api_common::es_guid(" 381b4222-f694-41f0-9685-ff5bb260df2e "));
        // Parcial, con texto sobrante (inyección) o caracteres inválidos.
        assert!(!api_common::es_guid("381b4222-f694-41f0-9685"));
        assert!(!api_common::es_guid("381b4222-f694-41f0-9685-ff5bb260df2e & calc"));
        assert!(!api_common::es_guid("381b4222-f694-41f0-9685-ff5bb260df2ex"));
        assert!(!api_common::es_guid(""));
        assert!(!api_common::es_guid("zzzzb422-f694-41f0-9685-ff5bb260df2e"));
    }

    // -- saneamiento de descripción -----------------------------------------

    #[test]
    fn descripcion_sanea_comodines_y_largo() {
        let s = saneamiento_descripcion("  Mi \"punto` de & prueba  ");
        // El «&» se convierte en « y » (con espacios), igual que la referencia
        // Python: no colapsa espacios dobles.
        assert_eq!(s, "Mi punto de  y  prueba");
        // Comillas, cometa (backtick) y & eliminados/convertidos.
        assert!(!s.contains('"') && !s.contains('`') && !s.contains('&'));
        // Control chars eliminados, límites de largo.
        let largo: String = saneamiento_descripcion(&"x".repeat(300));
        assert_eq!(largo.chars().count(), DESC_MAX);
        let con_control = saneamiento_descripcion("a\u{0007}b\u{0001}c");
        assert_eq!(con_control, "abc");
    }

    /// v2.4: descripción automática «DSTForge v{versión} - DD/MM/YYYY»
    /// cuando el usuario deja el campo vacío.
    #[test]
    fn descripcion_por_defecto_formato_esperado() {
        let d = descripcion_por_defecto();
        assert!(d.starts_with("DSTForge v"), "prefijo: {d}");
        assert!(d.contains(" - "), "separador « - »: {d}");
        let fecha = d.rsplit_once(" - ").map(|(_, f)| f).unwrap_or("");
        // DD/MM/YYYY estricto: 2 dígitos / 2 dígitos / 4 dígitos.
        let partes: Vec<&str> = fecha.split('/').collect();
        assert_eq!(partes.len(), 3, "fecha DD/MM/YYYY: {fecha}");
        assert!(partes[0].len() == 2 && partes[0].chars().all(|c| c.is_ascii_digit()), "DD");
        assert!(partes[1].len() == 2 && partes[1].chars().all(|c| c.is_ascii_digit()), "MM");
        assert!(partes[2].len() == 4 && partes[2].chars().all(|c| c.is_ascii_digit()), "YYYY");
    }

    // -- vssadmin ------------------------------------------------------------

    #[test]
    fn vss_a_bytes_decimal_gb() {
        // «5.35 GB» -> 5.35 * 1024^3 bytes.
        let r = vss_a_bytes("5.35", "GB").expect("debe convertir");
        assert_eq!(r, (5.35_f64 * (1024.0_f64).powi(3)).round() as i64);
    }

    #[test]
    fn vss_a_bytes_separador_millar_punto() {
        // «4.724.463.835 bytes» -> enteros (punto = millar, 3 dígitos tras él).
        assert_eq!(vss_a_bytes("4.724.463.835", "bytes"), Some(4_724_463_835));
    }

    #[test]
    fn vss_a_bytes_separador_millar_coma() {
        assert_eq!(vss_a_bytes("4,724,463,835", "bytes"), Some(4_724_463_835));
    }

    #[test]
    fn vss_a_bytes_separador_millar_espacio() {
        assert_eq!(vss_a_bytes("4 724 463 835", "bytes"), Some(4_724_463_835));
    }

    #[test]
    fn vss_a_bytes_unidad_obligatoria() {
        // Sin unidad reconocible: None (los GUID/porcentajes no se interpretan).
        assert_eq!(vss_a_bytes("5350", "porcentaje"), None);
        assert_eq!(vss_a_bytes("5.35", "gb"), Some((5.35_f64 * 1024.0_f64.powi(3)).round() as i64));
    }

    #[test]
    fn vss_regex_reconoce_cantidades() {
        let linea_en = "Used Shadow Copy Storage space: 5.35 GB (0%)";
        let cap = re_vss_cantidad().captures(linea_en).expect("cantidad EN");
        assert_eq!(&cap[1], "5.35");
        assert_eq!(&cap[2], "GB");
        let linea_es = "   Espacio de copia shadow usado:     4 724 463 835 bytes";
        let cap = re_vss_cantidad().captures(linea_es).expect("cantidad ES");
        assert_eq!(&cap[1], "4 724 463 835");
        assert_eq!(&cap[2], "bytes");
        // Porcentajes y GUIDs de volumen NO producen coincidencia.
        assert!(re_vss_cantidad().captures("Volumen: \\\\?\\Volume{abc-def}").is_none());
    }

    // -- interpretación de errores de Checkpoint-Computer --------------------

    #[test]
    fn checkpoint_error_24h() {
        let m = interpretar_error_checkpoint(
            "You cannot create a restore point within the last 24 hours.",
        );
        assert!(m.map(|s| s.contains("24 horas")).unwrap_or(false));
        let m = interpretar_error_checkpoint("No se puede crear un punto en las últimas 24 horas");
        assert!(m.map(|s| s.contains("24 horas")).unwrap_or(false));
    }

    #[test]
    fn checkpoint_error_proteccion_desactivada() {
        let m = interpretar_error_checkpoint("System protection is disabled for this drive");
        assert!(m.map(|s| s.contains("Protección del sistema")).unwrap_or(false));
        let m = interpretar_error_checkpoint("La Protección del sistema está desactivada");
        assert!(m.map(|s| s.contains("Protección del sistema")).unwrap_or(false));
    }

    #[test]
    fn checkpoint_error_desconocido_none() {
        assert!(interpretar_error_checkpoint("error totalmente raro").is_none());
        assert!(interpretar_error_checkpoint("").is_none());
    }

    // -- catálogos cerrados ---------------------------------------------------

    #[test]
    fn catalogo_tweaks_cerrado_e_ids_unicos() {
        assert_eq!(TWEAKS.len(), 11);
        let mut ids: Vec<&str> = TWEAKS.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        let antes = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), antes, "ids de tweaks duplicados");
        // Todos los objetivos son REG_DWORD o CLAVE.
        for t in TWEAKS {
            for o in t.objetivos {
                assert!(o.tipo == "REG_DWORD" || o.tipo == "CLAVE");
                assert!(o.colmena == "HKCU" || o.colmena == "HKLM");
            }
        }
    }

    // -- v2.3: exportar/importar configuración ------------------------------

    #[test]
    fn config_export_round_trip() {
        // Estado fake de TODOS los tweaks del catálogo (alterna activados).
        let estado: Vec<Value> = TWEAKS
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({"id": t.id, "activado": i % 2 == 0})
            })
            .collect();
        let prefs = serde_json::to_value(crate::ui_prefs::UiPrefs::default()).unwrap();
        let historial = json!([{"letra": "C", "fecha": "x"}]);
        let export = construir_config_export(&prefs, &estado, Some(&historial), "2026-12-20 12:00:00");
        assert_eq!(export["schema_version"], CONFIG_SCHEMA_VERSION);
        assert_eq!(export["app"], "dstforge");
        assert_eq!(export["exportado_en"], "2026-12-20 12:00:00");
        // El mapa de tweaks contiene exactamente los 11 ids del catálogo.
        let mapa = export["tweaks"].as_object().expect("tweaks es objeto");
        assert_eq!(mapa.len(), TWEAKS.len());
        for t in TWEAKS {
            assert!(mapa.get(t.id).is_some(), "falta el id {} en el export", t.id);
        }
        // hags (índice 5, impar → false); modo_juego (índice 4, par → true);
        // busqueda_web (índice 1, impar → false).
        assert_eq!(mapa["hags"], json!(false));
        assert_eq!(mapa["modo_juego"], json!(true));
        assert_eq!(mapa["busqueda_web"], json!(false));

        // ROUND-TRIP: el propio export debe ser un import válido; por defecto
        // aplicar_historial = false (no pisa el historial sin querer).
        let plan = validar_config_import(&export).expect("el export es un import válido");
        assert!(plan.ui_prefs.is_some());
        assert_eq!(plan.tweaks.len(), TWEAKS.len());
        assert!(plan.historial.is_none(), "historial NO se importa por defecto");

        // Con aplicar_historial=true explícito el historial sí entra.
        let mut obj = export.as_object().cloned().unwrap();
        obj.insert("aplicar_historial".to_string(), json!(true));
        let plan2 = validar_config_import(&Value::Object(obj)).unwrap();
        assert_eq!(plan2.historial, Some(historial));
    }

    #[test]
    fn config_import_validacion_estricta() {
        // schema_version obligatorio y exactamente 1.
        assert!(validar_config_import(&json!({})).is_err());
        assert!(validar_config_import(&json!({"schema_version": 2})).is_err());
        assert!(validar_config_import(&json!({"schema_version": "1"})).is_err());
        assert!(validar_config_import(&json!({"schema_version": 1.5})).is_err());
        // Cuerpo que no es objeto.
        assert!(validar_config_import(&json!([1, 2])).is_err());
        assert!(validar_config_import(&json!("hola")).is_err());
        // IDs desconocidos en tweaks → rechazo.
        assert!(validar_config_import(&json!({"schema_version": 1, "tweaks": {"no_existe": true}})).is_err());
        assert!(validar_config_import(&json!({"schema_version": 1, "tweaks": {"telemetria": true}})).is_err());
        // Valores no booleanos en tweaks → rechazo.
        assert!(validar_config_import(&json!({"schema_version": 1, "tweaks": {"hags": "si"}})).is_err());
        // Flags no booleanos → rechazo.
        assert!(validar_config_import(&json!({"schema_version": 1, "aplicar_tweaks": "si"})).is_err());
        assert!(validar_config_import(&json!({"schema_version": 1, "aplicar_ui_prefs": 1})).is_err());
        // ui_prefs inválidas (validador estricto reutilizado).
        assert!(validar_config_import(&json!({"schema_version": 1, "ui_prefs": {"idioma": "fr"}})).is_err());
        // Flags en false: la sección NO se valida ni se aplica (aunque sea
        // inválida en su contenido) — se omite sin error.
        let ok = validar_config_import(&json!({
            "schema_version": 1,
            "aplicar_tweaks": false,
            "aplicar_ui_prefs": false,
            "tweaks": {"cualquiera_quesea": 1},
            "ui_prefs": {"idioma": "fr"}
        }))
        .expect("con flags false las secciones se omiten");
        assert!(ok.tweaks.is_empty());
        assert!(ok.ui_prefs.is_none());
        // Ids válidos del catálogo se aceptan (con sus valores).
        let plan = validar_config_import(&json!({
            "schema_version": 1,
            "tweaks": {"busqueda_web": true, "hags": false}
        }))
        .unwrap();
        assert_eq!(plan.tweaks.len(), 2);
    }

    // -- v2.3: perfiles reversibles ----------------------------------------

    #[test]
    fn catalogo_perfiles_cerrado() {
        assert_eq!(PERFILES.len(), 3);
        // Ids de perfil únicos y no vacíos.
        let mut ids: Vec<&str> = PERFILES.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        let antes = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), antes, "ids de perfiles duplicados");
        // TODOS los cambios apuntan a ids reales del catálogo cerrado TWEAKS.
        for p in PERFILES {
            assert!(p.cambios.len() >= 2, "el perfil {} debe tocar >=2 tweaks", p.id);
            for c in p.cambios {
                assert!(
                    TWEAKS.iter().any(|t| t.id == c.id),
                    "perfil {} referencia el tweak inexistente {}",
                    p.id,
                    c.id
                );
            }
            // Sin ids duplicados dentro del mismo perfil.
            let mut ids_p: Vec<&str> = c_ids(p);
            ids_p.sort_unstable();
            let n = ids_p.len();
            ids_p.dedup();
            assert_eq!(ids_p.len(), n, "tweaks duplicados en el perfil {}", p.id);
        }
        // «equilibrado» es el perfil suave: 100% sin admin.
        let eq = PERFILES.iter().find(|p| p.id == "equilibrado").expect("equilibrado");
        assert!(
            eq.cambios.iter().all(|c| !tweak_requiere_admin(c.id)),
            "equilibrado no debe exigir admin"
        );
        // Criterio documentado: «gaming» NO toca desactivar_copilot.
        let gaming = PERFILES.iter().find(|p| p.id == "gaming").expect("gaming");
        assert!(
            !gaming.cambios.iter().any(|c| c.id == "desactivar_copilot"),
            "gaming no debe tocar Copilot (criterio documentado)"
        );
        // Los perfiles con admin lo declaran: gaming (hags) y privacidad
        // (telemetría + historial de actividad).
        let con_admin = |id: &str| {
            PERFILES
                .iter()
                .find(|p| p.id == id)
                .expect("perfil")
                .cambios
                .iter()
                .any(|c| tweak_requiere_admin(c.id))
        };
        assert!(con_admin("gaming"));
        assert!(con_admin("privacidad"));
    }

    /// Ids de tweaks de un perfil (helper de test).
    fn c_ids(p: &Perfil) -> Vec<&str> {
        p.cambios.iter().map(|c| c.id).collect()
    }

    #[test]
    fn catalogo_bloatware_cerrado() {
        assert_eq!(BLOATWARE_APPX.len(), 8);
        // Nada crítico del sistema dentro (por diseño).
        assert!(!es_bloatware_id("Microsoft.Edge"));
        assert!(!es_bloatware_id("Microsoft.WindowsStore"));
        assert!(!es_bloatware_id("Microsoft.WindowsCalculator"));
        // Whitelist estricta: cualquier id fuera del catálogo se rechaza.
        assert!(!es_bloatware_id(""));
        assert!(!es_bloatware_id("Microsoft.Copilot; rm -rf /"));
        assert!(es_bloatware_id("Microsoft.Copilot"));
        // Los 8 tienen nombre e icono SVG; store_id solo Some si sigue en la
        // Store (Bing News / Get Started / People están retiradas).
        for a in BLOATWARE_APPX {
            assert!(!a.nombre.is_empty());
            assert!(a.icono.ends_with(".svg"));
            if let Some(sid) = a.store_id {
                assert_eq!(sid.len(), 12, "store_id de {sid} con formato válido");
            }
        }
        assert!(bloatware_app("Microsoft.BingNews").unwrap().store_id.is_none());
        assert!(bloatware_app("Microsoft.Getstarted").unwrap().store_id.is_none());
        assert!(bloatware_app("Microsoft.People").unwrap().store_id.is_none());
        // El script de listado solo interpola ids del catálogo.
        let script = script_listar_bloatware();
        assert!(script.contains("Microsoft.Copilot"));
        assert!(script.contains("Get-AppxPackage"));
    }

    #[test]
    fn catalogo_bloatware_orden_natural() {
        // v2.0.x: el catálogo de bloatware se sirve ordenado con el mismo
        // comparador natural que las apps recomendadas (A–Z; dígitos al final).
        let cat = catalogo_bloatware_json();
        let nombres: Vec<&str> = cat
            .as_array()
            .expect("array de apps")
            .iter()
            .map(|a| a["nombre"].as_str().unwrap())
            .collect();
        assert_eq!(
            nombres,
            vec![
                "Bing News",
                "Bing Weather (Clima)",
                "Clipchamp",
                "Copilot",
                "Get Started (Consejos)",
                "Microsoft Solitaire Collection",
                "Microsoft To Do",
                "People (Contactos)",
            ],
            "orden A–Z esperado: {nombres:?}"
        );
        // El comparador compartido pone los nombres con dígito al final.
        assert_eq!(
            std::cmp::Ordering::Greater,
            crate::actualizaciones::orden_natural_nombres("7-Zip", "WinRAR")
        );
    }

    #[test]
    fn id_legacy_traducido() {
        assert_eq!(id_desde_alias("telemetria"), "telemetria_basica");
        assert_eq!(id_desde_alias("hags"), "hags");
    }

    #[test]
    fn permisos_tweaks_hkcu_sin_admin_hklm_con_admin() {
        // v2.0.x: los tweaks de solo-HKCU funcionan SIN elevación; los de
        // HKLM (telemetría, HAGS, historial de actividad) exigen admin.
        const HKCU_SOLOS: [&str; 8] = [
            "modo_juego",
            "busqueda_web",
            "sugerencias_inicio",
            "sin_publicidad_inicio",
            "menu_contextual",
            "reducir_efectos_visuales",
            "desactivar_copilot",
            "desactivar_recall",
        ];
        const HKLM_OBLIGATORIO: [&str; 3] = ["hags", "telemetria_basica", "sin_historial_actividad"];
        for id in HKCU_SOLOS {
            assert!(!tweak_requiere_admin(id), "{id} (HKCU) no debe exigir admin");
            let t = TWEAKS.iter().find(|t| t.id == id).expect("tweak en catálogo");
            assert!(
                t.objetivos.iter().all(|o| o.colmena == "HKCU"),
                "{id} debe ser solo-HKCU"
            );
        }
        for id in HKLM_OBLIGATORIO {
            assert!(tweak_requiere_admin(id), "{id} debe exigir admin");
        }
        // Id desconocido: nunca exige admin (el 400 lo decide el catálogo).
        assert!(!tweak_requiere_admin("no_existe"));
    }

    // -- protocolo de marcadores PS ------------------------------------------

    #[test]
    fn marker_ps_protocolo() {
        assert_eq!(marker_ps("OK|{\"a\":1}", ""), ("OK|".into(), "{\"a\":1}".into()));
        assert_eq!(marker_ps("NOTFOUND", ""), ("NOTFOUND".into(), "".into()));
        assert_eq!(marker_ps("PERMISO", ""), ("PERMISO".into(), "".into()));
        // v2.0.x: PERMISO arrastra el detalle real de la excepción.
        assert_eq!(
            marker_ps("PERMISO|Access is denied.", ""),
            ("PERMISO|".into(), "Access is denied.".into())
        );
        assert_eq!(marker_ps("", "boom"), ("SIN_MARCADOR".into(), "boom".into()));
        assert_eq!(marker_ps("FALLO|x", ""), ("FALLO|".into(), "x".into()));
    }

    #[test]
    fn mensaje_fallo_permiso_y_rc() {
        // v2.0.x: el permiso denegado NUNCA se atribuye a falta de
        // administrador; se reporta el motivo técnico real.
        assert_eq!(
            mensaje_fallo(1, "PERMISO", ""),
            "Windows denegó la operación de Registro (permisos)"
        );
        assert_eq!(
            mensaje_fallo(1, "PERMISO|", "Access is denied."),
            "Windows denegó la operación de Registro: Access is denied."
        );
        let m = mensaje_fallo(1, "PERMISO|", "Cannot write to the registry key.");
        assert!(!m.to_lowercase().contains("administrador"), "no debe afirmarse falta de admin: {m}");
        assert_eq!(mensaje_fallo(7, "SIN_MARCADOR", ""), "PowerShell devolvió el código 7");
        assert_eq!(mensaje_fallo(0, "FALLO|", "algo"), "algo");
    }

    // -- fix «FALLO | … | OK»: OK pelado, éxito vs. fallos -------------------

    #[test]
    fn marker_ps_reconoce_ok_pelado_y_distingue_fallos() {
        // v2.0.x (bug «FALLO | tweak | OK»): los scripts de escritura/borrado
        // emiten un «OK» PELADO (sin «|») y sus callers comparan
        // `marcador == "OK"`; el parser debe reconocerlo como ÉXITO.
        assert_eq!(marker_ps("OK", ""), ("OK".into(), "".into()));
        assert_eq!(marker_ps("OK\r\n", ""), ("OK".into(), "".into()));
        assert_eq!(marker_ps("  OK  ", ""), ("OK".into(), "".into()));
        // stdout sucio: líneas/espacios inesperados ANTES o DESPUÉS del
        // marcador no deben impedir su reconocimiento (búsqueda por línea,
        // de atrás hacia delante, tras trim).
        assert_eq!(
            marker_ps("hive: HKEY_CURRENT_USER\r\nOK\r\n", ""),
            ("OK".into(), "".into())
        );
        assert_eq!(
            marker_ps("OK\r\nmas basura inesperada\r\n", ""),
            ("OK".into(), "".into())
        );
        // «OK|json» (lectura de valor) NO se confunde con el OK pelado.
        assert_eq!(
            marker_ps("OK|{\"tipo\":\"REG_DWORD\",\"valor\":1}", ""),
            ("OK|".into(), "{\"tipo\":\"REG_DWORD\",\"valor\":1}".into())
        );
        // Éxito frente a permisos y fallos reales del protocolo.
        assert_eq!(
            marker_ps("PERMISO|Access is denied.", ""),
            ("PERMISO|".into(), "Access is denied.".into())
        );
        assert_eq!(marker_ps("PERMISO", ""), ("PERMISO".into(), "".into()));
        assert_eq!(
            marker_ps("FALLO|algo raro", ""),
            ("FALLO|".into(), "algo raro".into())
        );
        assert_eq!(marker_ps("NOTFOUND", ""), ("NOTFOUND".into(), "".into()));
        // Texto sucio que PARECE marcador no es éxito: «OKAY» y «ERROR|…»
        // caen en SIN_MARCADOR (el fallo del protocolo es «FALLO|…»).
        assert_eq!(marker_ps("OKAY", ""), ("SIN_MARCADOR".into(), "OKAY".into()));
        assert_eq!(
            marker_ps("ERROR|algo", ""),
            ("SIN_MARCADOR".into(), "ERROR|algo".into())
        );
        // Marcador en stdout manda sobre stderr (rc≠0 con salida reconocible).
        assert_eq!(marker_ps("OK", "aviso"), ("OK".into(), "".into()));
        // Un OK pelado con detalle no es el protocolo: solo la línea exacta.
        assert_eq!(
            marker_ps("OK x", ""),
            ("SIN_MARCADOR".into(), "OK x".into())
        );
    }

    #[test]
    fn scripts_reg_llevan_stop_y_out_null_en_new_item() {
        // v2.0.x: TODOS los scripts del Registro arrancan con
        // $ErrorActionPreference='Stop' y llevan el catch completo; el
        // New-Item de creación de claves intermedias va con -Force y su
        // objeto de clave descartado con «| Out-Null» para que stdout SOLO
        // contenga el marcador (si no, marker_ps recibe stdout sucio).
        let scripts: Vec<(&str, String)> = vec![
            (
                "leer",
                script_reg_leer("HKCU:\\Software\\Prueba", "Valor"),
            ),
            ("existe", script_reg_existe("HKCU:\\Software\\Prueba")),
            (
                "escribir",
                script_reg_escribir("HKCU:\\Software\\Prueba", "Valor", "([long]1)", "DWord"),
            ),
            ("borrar", script_reg_borrar("HKCU:\\Software\\Prueba", "Valor")),
            ("clave_vacia", script_reg_clave_vacia("HKCU:\\Software\\Prueba")),
            ("eliminar", script_reg_eliminar("HKCU:\\Software\\Prueba")),
        ];
        for (nombre, script) in &scripts {
            assert!(
                script.starts_with("$ErrorActionPreference='Stop';"),
                "{nombre}: el script debe empezar con $ErrorActionPreference='Stop'"
            );
            assert!(
                script.contains("catch [System.Management.Automation.ItemNotFoundException]"),
                "{nombre}: falta el catch de NOTFOUND"
            );
            assert!(script.contains("'FALLO|'"), "{nombre}: falta el catch de FALLO|");
            assert!(
                !script.contains("{ruta}") && !script.contains("{nombre_ps}"),
                "{nombre}: placeholders sin interpolar"
            );
            if script.contains("New-Item") {
                assert!(
                    script.contains("New-Item -Path 'HKCU:\\Software\\Prueba' -Force -ErrorAction Stop | Out-Null"),
                    "{nombre}: New-Item debe llevar -Force, -ErrorAction Stop y | Out-Null"
                );
                assert!(
                    !script.contains("$null = New-Item"),
                    "{nombre}: New-Item no debe asignar a $null (usa | Out-Null)"
                );
            }
        }
        // Los scripts que emiten el marcador de escritura llevan «OK» pelado.
        for nombre in ["escribir", "borrar", "clave_vacia", "eliminar", "existe"] {
            let script = match nombre {
                "escribir" => script_reg_escribir("HKCU:\\R", "V", "([long]1)", "DWord"),
                "borrar" => script_reg_borrar("HKCU:\\R", "V"),
                "clave_vacia" => script_reg_clave_vacia("HKCU:\\R"),
                "eliminar" => script_reg_eliminar("HKCU:\\R"),
                _ => script_reg_existe("HKCU:\\R"),
            };
            assert!(script.contains("'OK'"), "{nombre}: debe emitir el marcador 'OK'");
        }
    }

    // -- prueba EN VIVO real (PowerShell + Registro HKCU) ---------------------

    /// Aplicación + restauración REALES sobre un tweak HKCU seguro
    /// (`busqueda_web`), usando las funciones de producción (`toggle_tweak`,
    /// `estado_objetivo`, `restaurar_todo`) y el log de auditoría real.
    ///
    /// Se omite salvo `DSTFORGE_TEST_REG_VIVO=1` porque toca el Registro del
    /// usuario; ejecute con `DSTFORGE_DATA_DIR` aislado (p. ej. una carpeta
    /// temporal) para no ensuciar el respaldo/log de la app real:
    ///   $env:DSTFORGE_DATA_DIR="$PWD\.repro\data"; $env:DSTFORGE_TEST_REG_VIVO="1";
    ///   cargo test --bin dstforge prueba_viva_toggle_busqueda_web
    ///
    /// Garantiza volver al estado original EXACTO (valor, tipo y existencia)
    /// vía el respaldo que la propia prueba crea en el directorio aislado.
    #[test]
    fn prueba_viva_toggle_busqueda_web_aplicar_y_restaurar() {
        if std::env::var("DSTFORGE_TEST_REG_VIVO").ok().as_deref() != Some("1") {
            eprintln!("DSTFORGE_TEST_REG_VIVO != 1: prueba en vivo de Registro omitida");
            return;
        }
        let ajuste = TWEAKS.iter().find(|t| t.id == "busqueda_web").expect("tweak en catálogo");
        let objetivo = &ajuste.objetivos[0];
        // Estado original EXACTO (lo que debe quedar tras restaurar).
        let antes = estado_objetivo(objetivo);
        let respaldo_antes = snapshot_objetivo(objetivo);

        // 1) APLICAR (activar) con la función real: ok = true y estado leido
        //    «Aplicado» (activado = true).
        let (ok, mensaje) = toggle_tweak("busqueda_web", true);
        assert!(ok, "aplicar devolvió FALLO: {mensaje}");
        assert!(!mensaje.contains("FALLO"), "mensaje con FALLO: {mensaje}");
        let despues = estado_objetivo(objetivo);
        assert_eq!(
            despues.get("activado").and_then(Value::as_bool),
            Some(true),
            "el estado leído tras aplicar debe ser Activado: {despues}"
        );

        // 2) DESACTIVAR (el catálogo elimina el valor): ok = true.
        let (ok, mensaje) = toggle_tweak("busqueda_web", false);
        assert!(ok, "desactivar devolvió FALLO: {mensaje}");
        let borrado = estado_objetivo(objetivo);
        assert_eq!(
            borrado.get("activado"),
            Some(&Value::Null),
            "tras desactivar el valor debe faltar: {borrado}"
        );

        // 3) RESTAURAR todo con la función real: vuelve al estado EXACTO.
        let (ok, mensaje) = restaurar_todo();
        assert!(ok, "restaurar devolvió fallo: {mensaje}");
        let restaurado = estado_objetivo(objetivo);
        assert_eq!(
            restaurado, antes,
            "estado restaurado {restaurado} != original {antes}"
        );
        // El respaldo conserva la entrada del tweak usado.
        let respaldo = leer_respaldo_tweaks();
        assert!(respaldo.get("busqueda_web").is_some(), "respaldo de busqueda_web ausente");
        assert_eq!(
            respaldo["busqueda_web"]["entradas"][0], respaldo_antes,
            "la entrada respaldada no coincide con el estado original"
        );

        // 4) NINGÚN «FALLO | … | OK» en el log de auditoría real de esta
        //    ejecución; el log registra ACTIVADO/DESACTIVADO y la
        //    restauración completada.
        let log = std::fs::read_to_string(config::ruta_log()).unwrap_or_default();
        for linea in log.lines() {
            assert!(
                !linea.contains("FALLO | busqueda_web"),
                "el log sigue registrando un FALLO de busqueda_web: {linea}"
            );
        }
        assert!(log.contains("ACTIVADO | busqueda_web"), "falta ACTIVADO en el log");
        assert!(log.contains("DESACTIVADO | busqueda_web"), "falta DESACTIVADO en el log");
        assert!(log.contains("RESTAURADOS"), "falta la restauración en el log");
    }

    /// Aplicación + desactivación REALES de `desactivar_copilot` (HKCU
    /// Software\Policies\Microsoft\Windows\WindowsCopilot\TurnOffWindowsCopilot):
    /// la fila debe pasar a «Aplicado» (activado=true, valor=1) AL ACTIVAR y a
    /// «Por defecto» (valor ausente) AL DESACTIVAR, sin el «FALLO | … | OK» del
    /// bug marker_ps antiguo (el script de escritura emite «OK» pelado; el
    /// parser actual lo reconoce como marcador de éxito).
    ///
    /// Misma puerta que la prueba de `busqueda_web`:
    ///   $env:DSTFORGE_DATA_DIR="$PWD\.repro\data"; $env:DSTFORGE_TEST_REG_VIVO="1";
    ///   cargo test --bin dstforge prueba_viva_toggle_desactivar_copilot
    #[test]
    fn prueba_viva_toggle_desactivar_copilot_estado_consistente() {
        if std::env::var("DSTFORGE_TEST_REG_VIVO").ok().as_deref() != Some("1") {
            eprintln!("DSTFORGE_TEST_REG_VIVO != 1: prueba en vivo de Registro omitida");
            return;
        }
        let ajuste = TWEAKS
            .iter()
            .find(|t| t.id == "desactivar_copilot")
            .expect("tweak en catálogo");
        let objetivo = &ajuste.objetivos[0];
        // Estado original EXACTO (lo que debe quedar tras restaurar).
        let antes = estado_objetivo(objetivo);
        let respaldo_antes = snapshot_objetivo(objetivo);

        // 1) ACTIVAR con la función real: ok = true y estado leido «Aplicado»
        //    (activado = true, valor_actual = 1) de inmediato.
        let (ok, mensaje) = toggle_tweak("desactivar_copilot", true);
        assert!(ok, "activar devolvió FALLO: {mensaje}");
        let despues = estado_objetivo(objetivo);
        assert_eq!(
            despues.get("activado").and_then(Value::as_bool),
            Some(true),
            "el estado leído tras activar debe ser Aplicado: {despues}"
        );
        assert_eq!(
            despues.get("valor_actual").and_then(Value::as_i64),
            Some(1),
            "el valor leído tras activar debe ser 1: {despues}"
        );

        // 2) DESACTIVAR (el catálogo elimina el valor): ok = true y estado
        //    «Por defecto» (valor ausente -> activado = null).
        let (ok, mensaje) = toggle_tweak("desactivar_copilot", false);
        assert!(ok, "desactivar devolvió FALLO: {mensaje}");
        let borrado = estado_objetivo(objetivo);
        assert_eq!(
            borrado.get("activado"),
            Some(&Value::Null),
            "tras desactivar el valor debe faltar (Por defecto): {borrado}"
        );

        // 3) RESTAURAR todo con la función real: vuelve al estado EXACTO.
        let (ok, mensaje) = restaurar_todo();
        assert!(ok, "restaurar devolvió fallo: {mensaje}");
        let restaurado = estado_objetivo(objetivo);
        assert_eq!(
            restaurado, antes,
            "estado restaurado {restaurado} != original {antes}"
        );
        let respaldo = leer_respaldo_tweaks();
        assert!(
            respaldo.get("desactivar_copilot").is_some(),
            "respaldo de desactivar_copilot ausente"
        );
        assert_eq!(
            respaldo["desactivar_copilot"]["entradas"][0], respaldo_antes,
            "la entrada respaldada no coincide con el estado original"
        );

        // 4) NINGÚN «FALLO | desactivar_copilot» (firma del bug marker_ps
        //    antiguo): el log registra ACTIVADO/DESACTIVADO limpios.
        let log = std::fs::read_to_string(config::ruta_log()).unwrap_or_default();
        for linea in log.lines() {
            assert!(
                !linea.contains("FALLO | desactivar_copilot"),
                "el log sigue registrando un FALLO de desactivar_copilot: {linea}"
            );
        }
        assert!(
            log.contains("ACTIVADO | desactivar_copilot"),
            "falta ACTIVADO en el log"
        );
        assert!(
            log.contains("DESACTIVADO | desactivar_copilot"),
            "falta DESACTIVADO en el log"
        );
    }
}