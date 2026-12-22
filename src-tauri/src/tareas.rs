//! DSTForge v2.4 — gestor del Programador de tareas (Task Scheduler).
//!
//! Dos endpoints, siguiendo el patrón de `/api/sistema/inicio` y
//! `/api/sistema/inicio/toggle` (sistema.rs):
//!   * `GET  /api/sistema/tareas` — listado de tareas programadas vía
//!     PowerShell (`Get-ScheduledTask` + `Get-ScheduledTaskInfo` en JSON),
//!     ejecutado con `api_common::ejecutar_con_sondeo` (vía `ps_ejecutar`)
//!     y timeout acotado. Las tareas de `\Microsoft\Windows\` se OCULTAN por
//!     defecto (`?incluir_sistema=1` las incluye, siempre de solo lectura).
//!   * `POST /api/sistema/tareas/toggle` — habilitar/deshabilitar `{ruta,
//!     nombre, habilitar}` protegido con los gates CSRF/Origin/Host
//!     (`server::seguridad_post`), validación estricta, bloqueo total de
//!     `\Microsoft\Windows\` (403) y respaldo previo atómico en
//!     `%LOCALAPPDATA%\DSTForge\dstforge_tareas_backup.json` (.tmp + rename)
//!     para que el cambio sea 100% reversible.
//!
//! El listado y el toggle NUNCA interpolan input en un shell: PowerShell se
//! invoca con vector de argumentos (sin cmd.exe) y las rutas/nombres se
//! escapan duplicando comillas simples (regla `escapa_ps` del proyecto).

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{json, Value};
use std::time::Duration;

use crate::api_common;
use crate::config;

// ---------------------------------------------------------------------------
// Constantes y detección de tareas de sistema
// ---------------------------------------------------------------------------

/// Timeout del listado completo (Get-ScheduledTask puede tardar con cientos
/// de tareas de Windows). Acotado: al excederlo, `ps_ejecutar` devuelve Err.
const TIMEOUT_LISTAR: Duration = Duration::from_secs(25);
/// Timeout de cada operación de toggle (consulta + backup + cambio + reconsulta).
const TIMEOUT_TOGGLE: Duration = Duration::from_secs(15);

/// Nombre del archivo de respaldo reversible (dentro de la carpeta de datos,
/// es decir `%LOCALAPPDATA%\DSTForge\dstforge_tareas_backup.json`).
pub const ARCHIVO_RESPALDO: &str = "dstforge_tareas_backup.json";

/// `true` si la ruta de carpeta de la tarea pertenece al núcleo de Windows
/// (`\Microsoft\Windows\...`, sin sensibles a mayúsculas). Esas tareas se
/// muestran de solo lectura y el toggle las bloquea con 403.
pub fn es_sistema(ruta: &str) -> bool {
    ruta.trim()
        .to_lowercase()
        .starts_with("\\microsoft\\windows\\")
}

/// Recorta a `Option<&Value>` como texto sin espacios sobrantes; None/otros
/// tipos -> cadena vacía (tolerante con campos nulos de PowerShell).
fn texto_o_vacio(valor: Option<&Value>) -> String {
    match valor {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(v) if v.is_null() => String::new(),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

/// Normaliza una fecha de Task Scheduler: vacía, None y los centinelas
/// «nunca se ejecutó» (`0001-01-01 ...` y `1999-11-30 ...`, que Windows
/// emite para tareas que jamás han corrido) se devuelven como cadena vacía
/// (la UI los pinta como «—»).
pub fn normalizar_fecha(texto: &str) -> String {
    let t = texto.trim();
    if t.is_empty()
        || t.starts_with("0001-01-01")
        || t.starts_with("1999-11-30")
        || t == "1/1/0001 00:00:00"
    {
        return String::new();
    }
    t.to_string()
}

// ---------------------------------------------------------------------------
// Parser del JSON de PowerShell (lógica pura, testeable)
// ---------------------------------------------------------------------------

/// Convierte la lista cruda de `Get-ScheduledTask`/`Get-ScheduledTaskInfo`
/// (objeto único, arreglo o campos nulos) al contrato del frontend:
/// `{ruta, nombre, id_completo, estado, habilitada, autor, ultima_ejecucion,
/// ultimo_resultado, proxima_ejecucion, es_sistema, requiere_admin}`.
///
/// `incluir_sistema=false` (defecto) descarta `\Microsoft\Windows\*` para no
/// saturar la lista ni inducir errores peligrosos.
pub fn parsear_tareas(valor: Option<&Value>, incluir_sistema: bool) -> Vec<Value> {
    api_common::a_lista(valor)
        .into_iter()
        .filter_map(|t| {
            let ruta = texto_o_vacio(t.get("TaskPath"));
            let nombre = texto_o_vacio(t.get("TaskName"));
            if nombre.is_empty() {
                return None; // tarea sin nombre: descartada
            }
            let estado_raw = texto_o_vacio(t.get("State"));
            let estado = if estado_raw.is_empty() {
                "Unknown".to_string()
            } else {
                estado_raw
            };
            let es_sis = es_sistema(&ruta);
            if es_sis && !incluir_sistema {
                return None;
            }
            let run_level = texto_o_vacio(t.get("RunLevel"));
            Some(json!({
                "ruta": ruta,
                "nombre": nombre,
                "id_completo": format!("{ruta}{nombre}"),
                "estado": estado,
                "habilitada": !estado.eq_ignore_ascii_case("disabled"),
                "autor": texto_o_vacio(t.get("Author")),
                "ultima_ejecucion": normalizar_fecha(&texto_o_vacio(t.get("LastRunTime"))),
                "ultimo_resultado": t.get("LastTaskResult").and_then(Value::as_i64).unwrap_or(0),
                "proxima_ejecucion": normalizar_fecha(&texto_o_vacio(t.get("NextRunTime"))),
                "es_sistema": es_sis,
                // Estimación: núcleo de Windows o principal con RunLevel
                // «Highest» => tocarla normalmente exige elevación.
                "requiere_admin": es_sis || run_level.eq_ignore_ascii_case("highest"),
            }))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Validación estricta del toggle
// ---------------------------------------------------------------------------

/// Valida `{ruta, nombre}` del toggle: ambos no vacíos, la ruta debe empezar
/// por `\` (rutas de carpeta del Programador, ej. `\MiCarpeta\`), longitud
/// acotada y SIN caracteres de control (evita cualquier interpolación
/// problemática en el script PowerShell). Devuelve `Err(mensaje)` legible.
pub fn validar_tarea(ruta: &str, nombre: &str) -> Result<(), String> {
    let ruta = ruta.trim();
    let nombre = nombre.trim();
    if ruta.is_empty() {
        return Err("Falta la ruta de la tarea (ej. \\MiCarpeta\\)".to_string());
    }
    if nombre.is_empty() {
        return Err("Falta el nombre de la tarea".to_string());
    }
    if !ruta.starts_with('\\') {
        return Err(format!("La ruta debe empezar por «\\»: {ruta}"));
    }
    if ruta.chars().count() > 261 || nombre.chars().count() > 261 {
        return Err("Ruta o nombre demasiado largos (máx. 261 caracteres)".to_string());
    }
    if ruta.chars().any(|c| c.is_control()) || nombre.chars().any(|c| c.is_control()) {
        return Err("Ruta o nombre contienen caracteres de control no permitidos".to_string());
    }
    Ok(())
}

/// Escapa para un literal de PowerShell entre comillas simples: duplica cada
/// `'` (misma regla que `escapa_ps` del proyecto). El comando se pasa como
/// argumento de `-Command` (vector, sin cmd.exe), así este escape basta.
fn escapa_ps(texto: &str) -> String {
    texto.replace('\'', "''")
}

// ---------------------------------------------------------------------------
// Respaldo reversible (atomic .tmp + rename)
// ---------------------------------------------------------------------------

/// Ruta real del respaldo: `%LOCALAPPDATA%\DSTForge\dstforge_tareas_backup.json`
/// (o el override `DSTFORGE_DATA_DIR`, igual que el resto de datos).
pub fn ruta_respaldo_tareas() -> std::path::PathBuf {
    config::directorio_datos().join(ARCHIVO_RESPALDO)
}

/// Desanida recursivamente entradas legacy: una entrada que es a su vez un
/// objeto con clave `"respaldos"` (anidamiento del bug viejo, ver abajo) se
/// expande para recuperar sus entradas reales. Los objetos con `"respaldos"`
/// que NO son arreglo se conservan tal cual.
fn desanidar_legados(lista: &[Value]) -> Vec<Value> {
    let mut salida: Vec<Value> = Vec::new();
    for e in lista {
        if let Some(Value::Array(interno)) = e.get("respaldos") {
            salida.extend(desanidar_legados(interno));
        } else {
            salida.push(e.clone());
        }
    }
    salida
}

/// Lectura tolerante del respaldo (ausente/corrupto => lista vacía, NUNCA
/// panics). Extrae la clave `"respaldos"` del objeto canónico
/// `{"respaldos": [...]}`; un arreglo directo también se acepta (compat).
///
/// CRI-05: antes el lector pasaba el objeto raíz por `a_lista`, que lo
/// envolvía como UN único elemento; cada escritura anidaba el documento
/// entero (`{"respaldos": [{"respaldos": [...]}, nueva]}`) y el `retain`
/// de deduplicación nunca encontraba `id_completo` en la superficie. Aquí se
/// extrae el arreglo real y se desanidan las entradas legacy ya persistidas
/// (migración transparente en memoria: no se re-escribe el archivo anidado).
pub fn leer_respaldo_tareas(ruta_archivo: &std::path::Path) -> Vec<Value> {
    let Ok(texto) = std::fs::read_to_string(ruta_archivo) else {
        return Vec::new(); // ausente/ilegible: sin respaldos previos
    };
    let Some(valor) = api_common::extraer_json_lista(&texto) else {
        return Vec::new(); // JSON irreconocible: lista vacía
    };
    let base: Vec<Value> = match &valor {
        Value::Object(_) => match valor.get("respaldos") {
            Some(Value::Array(lista)) => lista.clone(),
            _ => Vec::new(), // objeto sin «respaldos» arreglo: vacío
        },
        Value::Array(lista) => lista.clone(), // compat: arreglo directo
        _ => Vec::new(),
    };
    desanidar_legados(&base)
}

/// Guarda el estado PREVIO de la tarea (reversibilidad 100%) en `ruta_archivo`
/// con escritura atómica: archivo `.tmp` + rename. Conserva entradas previas
/// de OTRAS tareas; la entrada de esta tarea se reemplaza (misma `id_completo`
/// => se sobrescribe con el último estado previo conocido).
///
/// Cada entrada: `{id_completo, ruta, nombre, habilitada_previa, fecha}`.
/// `ruta_archivo` existe como parámetro para poder probarlo en un directorio
/// temporal sin tocar el real del usuario.
pub fn escribir_respaldo_tareas(
    ruta_archivo: &std::path::Path,
    id_completo: &str,
    ruta: &str,
    nombre: &str,
    habilitada_previa: bool,
) -> Result<(), String> {
    // Lectura tolerante del respaldo anterior (ausente/corrupto => lista
    // vacía). CRI-05: extrae el arreglo real de `"respaldos"` y desanida las
    // entradas legacy, así el `retain` de abajo deduplica de verdad y el
    // archivo se reescribe SIEMPRE con un único nivel `{"respaldos": [...]}`.
    let mut respaldo: Vec<Value> = leer_respaldo_tareas(ruta_archivo);
    respaldo.retain(|e| e.get("id_completo").and_then(Value::as_str) != Some(id_completo));
    respaldo.push(json!({
        "id_completo": id_completo,
        "ruta": ruta,
        "nombre": nombre,
        "habilitada_previa": habilitada_previa,
        "fecha": api_common::marca_local(),
    }));
    if let Some(padre) = ruta_archivo.parent() {
        let _ = std::fs::create_dir_all(padre);
    }
    let tmp = {
        let mut nombre_tmp = ruta_archivo.as_os_str().to_os_string();
        nombre_tmp.push(".tmp");
        std::path::PathBuf::from(nombre_tmp)
    };
    let cuerpo = serde_json::to_string_pretty(&json!({ "respaldos": respaldo }))
        .map_err(|e| format!("JSON de respaldo inválido: {e}"))?;
    std::fs::write(&tmp, cuerpo)
        .map_err(|e| format!("No se pudo escribir {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, ruta_archivo)
        .map_err(|e| format!("No se pudo renombrar el respaldo: {e}"))?;
    Ok(())
}

/// Restaura el estado PREVIO de cada entrada del respaldo en el archivo real
/// (`ruta_respaldo_tareas`), reutilizando `cambiar_estado_tarea` (que consulta
/// el estado actual, respalda y aplica Enable/Disable con idempotencia: si la
/// tarea ya está en el estado pedido, no toca nada).
///
/// Devuelve `(total_entradas, restauradas, errores)`. NUNCA paniquea:
/// respaldo ausente/corrupto => `(0, 0, [])`. Cada error por entrada se
/// acumula sin abortar el resto (lo consume `deshacer_todo_dstforge`).
pub fn restaurar_tareas_respaldadas() -> (usize, usize, Vec<String>) {
    let entradas = leer_respaldo_tareas(&ruta_respaldo_tareas());
    let total = entradas.len();
    let mut restauradas = 0usize;
    let mut errores: Vec<String> = Vec::new();
    for e in &entradas {
        let ruta = e.get("ruta").and_then(Value::as_str).unwrap_or("");
        let nombre = e.get("nombre").and_then(Value::as_str).unwrap_or("");
        let Some(habilitada) = e.get("habilitada_previa").and_then(Value::as_bool) else {
            continue; // entrada sin estado previo legible: se omite
        };
        if ruta.is_empty() || nombre.is_empty() {
            continue;
        }
        match cambiar_estado_tarea(ruta, nombre, habilitada) {
            Ok((codigo, _valor)) if (200..300).contains(&codigo) => restauradas += 1,
            Ok((_, valor)) => {
                let detalle = valor
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("cambio rechazado");
                errores.push(format!("{ruta}{nombre}: {detalle}"));
            }
            Err(e) => errores.push(format!("{ruta}{nombre}: {e}")),
        }
    }
    (total, restauradas, errores)
}

// ---------------------------------------------------------------------------
// Listado (PowerShell)
// ---------------------------------------------------------------------------

/// Script PowerShell del listado: `Get-ScheduledTask` + `Get-ScheduledTaskInfo`
/// por tarea, con salida UTF-8 y JSON compacto. `Get-ScheduledTaskInfo` puede
/// fallar en tareas raras: se captura con try/catch y se emiten campos
/// vacíos/0 (el parser los normaliza). Sin datos sensibles de interpolación:
/// el script es FIJO (ningún input del usuario entra aquí).
const SCRIPT_LISTAR: &str = r#"[Console]::OutputEncoding=[Text.Encoding]::UTF8;
$ErrorActionPreference='SilentlyContinue';
$filas=@(Get-ScheduledTask | ForEach-Object {
  $t=$_; $info=$null; try{ $info=$t | Get-ScheduledTaskInfo } catch {};
  $rl=''; try{ $p=@($t.Principals)[0]; if($p){ $rl=[string]$p.RunLevel } } catch {};
  [pscustomobject]@{
    TaskPath=[string]$t.TaskPath;
    TaskName=[string]$t.TaskName;
    State=[string]$t.State;
    Author=[string]$t.Author;
    RunLevel=$rl;
    LastRunTime= if($info -and $info.LastRunTime){ $info.LastRunTime.ToString('yyyy-MM-dd HH:mm:ss') } else { '' };
    LastTaskResult= if($info -and $null -ne $info.LastTaskResult){ [long]$info.LastTaskResult } else { 0 };
    NextRunTime= if($info -and $info.NextRunTime){ $info.NextRunTime.ToString('yyyy-MM-dd HH:mm:ss') } else { '' }
  }
});
$filas | ConvertTo-Json -Depth 3 -Compress"#;

/// Lista las tareas programadas reales. Err(mensaje) si PowerShell falla o
/// excede el timeout; lista vacía si no hay ninguna tarea parseable.
pub fn listar_tareas(incluir_sistema: bool) -> Result<Vec<Value>, String> {
    let salida = api_common::ps_ejecutar(SCRIPT_LISTAR, TIMEOUT_LISTAR)?;
    let valor = api_common::extraer_json_lista(&salida);
    Ok(parsear_tareas(valor.as_ref(), incluir_sistema))
}

// ---------------------------------------------------------------------------
// Toggle (PowerShell): consulta estado -> respaldo -> Enable/Disable -> reconsulta
// ---------------------------------------------------------------------------

/// Estado actual `Ready|Running|Disabled|...` de una tarea concreta.
/// Err con el detalle de PowerShell si no existe o no es legible.
fn consultar_estado_tarea(ruta: &str, nombre: &str) -> Result<String, String> {
    let script = format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8;\
$ErrorActionPreference='Stop';\
(Get-ScheduledTask -TaskPath '{}' -TaskName '{}').State",
        escapa_ps(ruta.trim()),
        escapa_ps(nombre.trim())
    );
    let salida = api_common::ps_ejecutar(&script, TIMEOUT_TOGGLE)?;
    let estado = salida.trim().to_string();
    if estado.is_empty() {
        return Err("Estado de tarea no legible".to_string());
    }
    Ok(estado)
}

/// ¿El fallo de PowerShell indica falta de privilegios? Busca marcadores ES/EN
/// y el HRESULT 0x80070005 (E_ACCESSDENIED) que emite el cmdlet al negarse.
fn es_fallo_permisos(stderr: &str) -> bool {
    let s = stderr.to_lowercase();
    s.contains("access")
        || s.contains("denied")
        || s.contains("denegado")
        || s.contains("privilege")
        || s.contains("privilegio")
        || s.contains("acceso")
        || s.contains("0x80070005")
        || s.contains("80070005")
}

/// Resultado del toggle: código HTTP a devolver + cuerpo JSON.
type ResultadoToggle = Result<(u16, Value), String>;

/// Cambia el estado habilitado/deshabilitado de una tarea NO sistema:
///   1) consulta el estado actual (404 si la tarea no existe);
///   2) escribe el respaldo PREVIO (500 si falla: no se toca nada);
///   3) ejecuta `Disable-ScheduledTask` / `Enable-ScheduledTask` (403 con
///      `requiere_admin` si el token actual no tiene privilegios);
///   4) reconsulta el estado y devuelve `{ok, estado, habilitada, mensaje}`.
///
/// El bloqueo `\Microsoft\Windows\` NO se hace aquí: lo aplica el handler
/// (403 `tarea_sistema`) ANTES de entrar, para no gastar PowerShell.
pub fn cambiar_estado_tarea(ruta: &str, nombre: &str, habilitar: bool) -> ResultadoToggle {
    let ruta = ruta.trim();
    let nombre = nombre.trim();
    let id_completo = format!("{ruta}{nombre}");

    // 1) Estado actual.
    let estado_previo = match consultar_estado_tarea(ruta, nombre) {
        Ok(e) => e,
        Err(e) => {
            return Ok((
                404,
                json!({
                    "error": format!("Tarea no encontrada o no accesible ({id_completo}): {e}"),
                }),
            ));
        }
    };
    let habilitada_previa = !estado_previo.eq_ignore_ascii_case("disabled");
    if habilitada_previa == habilitar {
        // Ya está en el estado pedido: idempotente, sin tocar nada.
        return Ok((
            200,
            json!({
                "ok": true,
                "estado": estado_previo,
                "habilitada": habilitada_previa,
                "mensaje": format!(
                    "La tarea «{nombre}» ya está {}",
                    if habilitar { "habilitada" } else { "deshabilitada" }
                ),
            }),
        ));
    }

    // 2) Respaldo del estado PREVIO (si falla, no se modifica nada).
    if let Err(e) = escribir_respaldo_tareas(
        &ruta_respaldo_tareas(),
        &id_completo,
        ruta,
        nombre,
        habilitada_previa,
    ) {
        return Ok((
            500,
            json!({
                "error": format!(
                    "No se pudo escribir el respaldo ({ARCHIVO_RESPALDO}); no se modificó nada: {e}"
                ),
            }),
        ));
    }

    // 3) Cambio real: Enable/Disable-ScheduledTask con argumentos escapados.
    let cmdlet = if habilitar {
        "Enable-ScheduledTask"
    } else {
        "Disable-ScheduledTask"
    };
    let script = format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8;\
$ErrorActionPreference='Stop';\
{cmdlet} -TaskPath '{}' -TaskName '{}' | Out-Null",
        escapa_ps(ruta),
        escapa_ps(nombre)
    );
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ]);
    let salida = api_common::ejecutar_con_sondeo(&mut cmd, TIMEOUT_TOGGLE, None);
    if salida.agotado {
        return Ok((
            500,
            json!({ "error": "PowerShell excedió el tiempo límite" }),
        ));
    }
    if let Some(fallo) = &salida.fallo {
        return Ok((
            500,
            json!({ "error": format!("No se pudo ejecutar el cambio: {fallo}") }),
        ));
    }
    if salida.codigo != 0 {
        let detalle = salida.stderr.trim().to_string();
        if es_fallo_permisos(&detalle) {
            return Ok((
                403,
                json!({
                    "error": format!(
                        "Se requieren privilegios de administrador para «{cmdlet}» \
                ({nombre}); ejecuta DSTForge en Modo administrador / administrator mode is required"
                    ),
                    "codigo": "requiere_admin",
                }),
            ));
        }
        let sufijo = if detalle.is_empty() {
            String::new()
        } else {
            format!(": {detalle}")
        };
        return Ok((500, json!({ "error": format!("El cambio falló{sufijo}") })));
    }

    // 4) Reconsulta del estado resultante.
    let estado_nuevo = match consultar_estado_tarea(ruta, nombre) {
        Ok(e) => e,
        Err(_) => estado_previo.clone(), // el cambio se aplicó; la reconsulta es cosmética
    };
    let habilitada_nueva = !estado_nuevo.eq_ignore_ascii_case("disabled");
    let marca = api_common::marca_local();
    api_common::escribir_log(&[format!(
        "[{marca}] Tareas | {cmdlet} {id_completo} | {estado_previo} -> {estado_nuevo}"
    )]);
    Ok((
        200,
        json!({
            "ok": true,
            "estado": estado_nuevo,
            "habilitada": habilitada_nueva,
            "mensaje": format!(
                "Tarea «{nombre}» {} · respaldo en {ARCHIVO_RESPALDO}",
                if habilitar { "habilitada" } else { "deshabilitada" }
            ),
        }),
    ))
}

// ---------------------------------------------------------------------------
// Handlers HTTP
// ---------------------------------------------------------------------------

/// `GET /api/sistema/tareas[?incluir_sistema=1]`: listado de tareas
/// programadas. Por defecto oculta `\Microsoft\Windows\*`; la consulta
/// incluye siempre el flag `admin` (el frontend avisa si faltan permisos).
pub async fn api_tareas(axum::extract::RawQuery(query): axum::extract::RawQuery) -> Response {
    let params = api_common::parse_query(query.as_deref());
    let incluir_sistema = matches!(
        params.get("incluir_sistema").map(String::as_str),
        Some("1") | Some("true")
    );
    // bloqueante devuelve Result<Result<Vec, String>, String> (join + interno).
    match api_common::bloqueante(move || listar_tareas(incluir_sistema)).await {
        Ok(Ok(tareas)) => api_common::json_resp(json!({
            "ok": true,
            "tareas": tareas,
            "total": tareas.len(),
            "admin": config::es_admin(),
        })),
        Ok(Err(e)) | Err(e) => api_common::json_error(
            500,
            &format!("No se pudo listar las tareas programadas: {e}"),
        ),
    }
}

/// `POST /api/sistema/tareas/toggle` `{ruta, nombre, habilitar}`.
/// Gates CSRF/Origin/Host (`server::seguridad_post`), validación estricta
/// (400), bloqueo de `\Microsoft\Windows\` (403 `tarea_sistema`) y respaldo
/// previo antes de cualquier cambio.
pub async fn api_tareas_toggle(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let ruta = valor
        .get("ruta")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let nombre = valor
        .get("nombre")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let habilitar = match valor.get("habilitar") {
        Some(Value::Bool(b)) => *b,
        _ => {
            return api_common::json_error(
                400,
                "Falta el campo booleano «habilitar» (true = habilitar, false = deshabilitar)",
            );
        }
    };
    if let Err(mensaje) = validar_tarea(&ruta, &nombre) {
        return api_common::json_error(400, &mensaje);
    }
    if es_sistema(&ruta) {
        return api_common::json_error_codigo(
            403,
            "tarea_sistema",
            "Las tareas de \\Microsoft\\Windows\\ son de solo lectura (lista y acciones) / \
\\Microsoft\\Windows\\ tasks are read-only (view and actions)",
        );
    }
    // bloqueante devuelve Result<Result<(u16, Value), String>, String>.
    match api_common::bloqueante(move || cambiar_estado_tarea(&ruta, &nombre, habilitar)).await {
        Ok(Ok((200, valor))) => api_common::json_resp(valor),
        Ok(Ok((codigo, valor))) => api_common::json_resp_codigo(codigo, valor),
        Ok(Err(e)) | Err(e) => {
            api_common::json_error(500, &format!("No se pudo cambiar la tarea: {e}"))
        }
    }
}

// ---------------------------------------------------------------------------
// Pruebas (parser, validación, respaldo atómico y HTTP real)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tarea_json(ruta: &str, nombre: &str, estado: &str) -> Value {
        json!({
            "TaskPath": ruta,
            "TaskName": nombre,
            "State": estado,
            "Author": "AUTORIDAD\\Usuario",
            "RunLevel": "LeastPrivilege",
            "LastRunTime": "2026-12-01 10:00:00",
            "LastTaskResult": 0,
            "NextRunTime": "2026-12-22 10:00:00"
        })
    }

    // -- Parser: objeto único vs arreglo, campos nulos y filtros ------------

    #[test]
    fn parser_acepta_objeto_unico_o_arreglo() {
        let unico = tarea_json("\\MiCarpeta\\", "MiTarea", "Ready");
        let solo = parsear_tareas(Some(&unico), false);
        assert_eq!(solo.len(), 1, "objeto único -> 1 tarea");
        assert_eq!(solo[0]["id_completo"], "\\MiCarpeta\\MiTarea");
        assert_eq!(solo[0]["estado"], "Ready");
        assert_eq!(solo[0]["habilitada"], true);
        assert_eq!(solo[0]["ultima_ejecucion"], "2026-12-01 10:00:00");
        assert_eq!(solo[0]["ultimo_resultado"], 0);

        let arreglo = json!([unico, tarea_json("\\Otra\\", "Otra", "Running")]);
        let todos = parsear_tareas(Some(&arreglo), false);
        assert_eq!(todos.len(), 2, "arreglo -> todas las tareas");
        assert_eq!(todos[1]["estado"], "Running");
        assert_eq!(todos[1]["habilitada"], true);
    }

    #[test]
    fn parser_campo_nulo_o_ausente_no_rompe() {
        let nula = json!({
            "TaskPath": null, "TaskName": "SoloNombre", "State": null,
            "Author": null, "RunLevel": null, "LastRunTime": null,
            "LastTaskResult": null, "NextRunTime": null
        });
        let sin_claves = json!({ "TaskName": "Minimo" });
        let vacio = json!(null);
        for caso in [&nula, &sin_claves, &vacio] {
            let salida = parsear_tareas(Some(caso), false);
            if caso["TaskName"].is_null() {
                assert!(salida.is_empty(), "TaskName nulo => descartada");
            } else {
                assert_eq!(salida.len(), 1);
                assert_eq!(salida[0]["estado"], "Unknown");
                assert_eq!(salida[0]["habilitada"], true);
                assert_eq!(salida[0]["ultimo_resultado"], 0);
                assert_eq!(salida[0]["ultima_ejecucion"], "");
                assert_eq!(salida[0]["ruta"], "");
            }
        }
        // Centinela «nunca ejecutada» de PowerShell => fecha vacía.
        let centinela = json!([{
            "TaskPath": "\\X\\", "TaskName": "Nunca", "State": "Ready",
            "LastRunTime": "0001-01-01 00:00:00", "NextRunTime": ""
        }]);
        let salida = parsear_tareas(Some(&centinela), false);
        assert_eq!(salida[0]["ultima_ejecucion"], "");
        // Centinela alternativo de Windows: 1999-11-30 => «sin ejecutar».
        let centinela99 = json!([{
            "TaskPath": "\\X\\", "TaskName": "Nunca99", "State": "Ready",
            "LastRunTime": "1999-11-30 00:00:00"
        }]);
        let salida99 = parsear_tareas(Some(&centinela99), false);
        assert_eq!(salida99[0]["ultima_ejecucion"], "");
    }

    #[test]
    fn parser_detecta_es_sistema_y_filtro_incluir_sistema() {
        let mixta = json!([
            tarea_json("\\Microsoft\\Windows\\TaskScheduler\\", "Registry", "Ready"),
            tarea_json(
                "\\Microsoft\\Windows\\UpdateOrchestrator\\",
                "Reboot",
                "Ready"
            ),
            tarea_json("\\MiCarpeta\\", "Usuario", "Disabled"),
        ]);
        let por_defecto = parsear_tareas(Some(&mixta), false);
        assert_eq!(
            por_defecto.len(),
            1,
            "por defecto oculta \\Microsoft\\Windows\\*"
        );
        assert_eq!(por_defecto[0]["id_completo"], "\\MiCarpeta\\Usuario");

        let con_sistema = parsear_tareas(Some(&mixta), true);
        assert_eq!(con_sistema.len(), 3);
        assert_eq!(con_sistema[0]["es_sistema"], true);
        assert_eq!(
            con_sistema[0]["requiere_admin"], true,
            "núcleo Windows => admin"
        );
        assert_eq!(con_sistema[2]["es_sistema"], false);
        assert_eq!(
            con_sistema[2]["habilitada"], false,
            "Disabled => habilitada=false"
        );
        // Mayúsculas distintas también cuentan como sistema.
        assert!(es_sistema("\\MICROSOFT\\Windows\\Foo\\"));
        assert!(es_sistema("\\microsoft\\windows\\"));
        assert!(!es_sistema("\\MicrosoftOffice\\Foo\\"));
    }

    #[test]
    fn parser_runlevel_highest_marca_requiere_admin() {
        let elevada = json!([{
            "TaskPath": "\\Terceros\\", "TaskName": "Elevada", "State": "Ready",
            "RunLevel": "Highest"
        }]);
        let salida = parsear_tareas(Some(&elevada), false);
        assert_eq!(salida[0]["es_sistema"], false);
        assert_eq!(salida[0]["requiere_admin"], true);
    }

    // -- Validación estricta del toggle ---------------------------------------

    #[test]
    fn validacion_rechaza_ruta_o_nombre_invalidos() {
        assert!(validar_tarea("\\MiCarpeta\\", "MiTarea").is_ok());
        // Ruta vacía / sin «\» inicial.
        assert!(validar_tarea("", "MiTarea").is_err());
        assert!(validar_tarea("MiCarpeta\\", "MiTarea").is_err());
        // Nombre vacío.
        assert!(validar_tarea("\\MiCarpeta\\", "").is_err());
        // Caracteres de control.
        assert!(validar_tarea("\\MiCarpeta\\\n\\", "MiTarea").is_err());
        assert!(validar_tarea("\\MiCarpeta\\", "Mi\u{0007}Tarea").is_err());
        // Demasiado largos.
        let larga = "\\X\\".to_string() + &"y".repeat(260);
        assert!(validar_tarea(&larga, "ok").is_err());
        assert!(validar_tarea("\\X\\", &"z".repeat(262)).is_err());
    }

    #[test]
    fn escape_ps_duplica_comillas_simples() {
        assert_eq!(escapa_ps("O'Brien"), "O''Brien");
        assert_eq!(escapa_ps("\\MiCarpeta\\"), "\\MiCarpeta\\");
    }

    // -- Respaldo atómico ------------------------------------------------------

    #[test]
    fn respaldo_escribe_previo_atomico_y_reemplaza_misma_tarea() {
        let dir = std::env::temp_dir().join(format!("dstforge_tareas_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ruta = dir.join(ARCHIVO_RESPALDO);
        // Escritura inicial: crea carpeta, archivo y deja el .tmp consumido.
        escribir_respaldo_tareas(&ruta, "\\X\\T", "\\X\\", "T", true).unwrap();
        assert!(ruta.exists(), "el respaldo existe");
        assert!(
            !ruta.with_extension("json.tmp").exists(),
            "no queda .tmp colgando"
        );
        // Segunda tarea: conserva la primera.
        escribir_respaldo_tareas(&ruta, "\\Y\\U", "\\Y\\", "U", false).unwrap();
        // Misma tarea otra vez: reemplaza, NO duplica.
        escribir_respaldo_tareas(&ruta, "\\X\\T", "\\X\\", "T", true).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        let valor: Value = serde_json::from_str(&texto).unwrap();
        let respaldos = valor["respaldos"].as_array().unwrap();
        assert_eq!(respaldos.len(), 2, "2 tareas distintas, sin duplicados");
        let x = respaldos
            .iter()
            .find(|e| e["id_completo"] == "\\X\\T")
            .expect("entrada de \\X\\T");
        assert_eq!(x["habilitada_previa"], true);
        assert!(x["fecha"].as_str().map(|s| !s.is_empty()).unwrap_or(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CRI-05: varias escrituras secuenciales deben dejar SIEMPRE un único
    /// nivel `{"respaldos": [...]}` con una entrada plana por tarea (antes,
    /// cada lectura envolvía el objeto entero y anulaba el `retain`).
    #[test]
    fn respaldo_persiste_un_solo_nivel_sin_anidamiento() {
        let dir =
            std::env::temp_dir().join(format!("dstforge_tareas_nivel_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ruta = dir.join(ARCHIVO_RESPALDO);
        escribir_respaldo_tareas(&ruta, "\\A\\T1", "\\A\\", "T1", true).unwrap();
        escribir_respaldo_tareas(&ruta, "\\B\\T2", "\\B\\", "T2", false).unwrap();
        escribir_respaldo_tareas(&ruta, "\\C\\T3", "\\C\\", "T3", true).unwrap();

        let texto = std::fs::read_to_string(&ruta).unwrap();
        let valor: Value = serde_json::from_str(&texto).unwrap();
        let respaldos = valor["respaldos"]
            .as_array()
            .expect("«respaldos» es un arreglo");
        assert_eq!(respaldos.len(), 3, "3 entradas planas, sin anidamiento");
        for e in respaldos {
            assert!(e.get("respaldos").is_none(), "entrada anidada: {e}");
            assert!(e.get("id_completo").and_then(Value::as_str).is_some());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CRI-05 (migración transparente): un respaldo legacy anidado
    /// `{"respaldos": [{"respaldos": [entrada]}, nueva]}` se lee plano y, al
    /// re-escribirse, persiste todas las entradas en un solo nivel.
    #[test]
    fn respaldo_migra_json_legacy_anidado_en_lectura() {
        let dir =
            std::env::temp_dir().join(format!("dstforge_tareas_legacy_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ruta = dir.join(ARCHIVO_RESPALDO);
        let legacy = json!({
            "respaldos": [
                { "respaldos": [
                    { "id_completo": "\\Vieja\\T", "ruta": "\\Vieja\\", "nombre": "T",
                      "habilitada_previa": true, "fecha": "2025-01-01 00:00" }
                ] },
                { "id_completo": "\\Nueva\\T", "ruta": "\\Nueva\\", "nombre": "T",
                  "habilitada_previa": false, "fecha": "2025-01-02 00:00" }
            ]
        });
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&ruta, serde_json::to_string_pretty(&legacy).unwrap()).unwrap();

        // La lectura desanida: 2 entradas reales, ninguna anidada.
        let leido = leer_respaldo_tareas(&ruta);
        assert_eq!(leido.len(), 2);
        assert!(leido.iter().all(|e| e.get("respaldos").is_none()));

        // Re-escritura (con otra tarea nueva): JSON final plano de un nivel.
        escribir_respaldo_tareas(&ruta, "\\Otra\\T", "\\Otra\\", "T", true).unwrap();
        let valor: Value = serde_json::from_str(&std::fs::read_to_string(&ruta).unwrap()).unwrap();
        let respaldos = valor["respaldos"]
            .as_array()
            .expect("arreglo de un único nivel");
        assert_eq!(respaldos.len(), 3, "2 legacy + 1 nueva, todas planas");
        assert!(respaldos.iter().all(|e| e.get("respaldos").is_none()));
        assert!(
            respaldos.iter().any(|e| e["id_completo"] == "\\Vieja\\T"),
            "la entrada legacy se conserva sin perderse"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // -- HTTP real (router mínimo con los 2 handlers) --------------------------

    /// Arranca un router mínimo SOLO con las rutas de tareas (mismo patrón de
    /// helpers crudos por TcpStream que usa el test de humo de server.rs).
    async fn arrancar_servidor_tareas(token: &str) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let puerto = listener.local_addr().unwrap().port();
        let estado = std::sync::Arc::new(crate::server::EstadoServidor {
            token: token.to_string(),
            puerto,
            escaneo: std::sync::Arc::new(crate::scan::EstadoEscaneo::default()),
        });
        let app = axum::Router::new()
            .route("/api/sistema/tareas", axum::routing::get(api_tareas))
            .route(
                "/api/sistema/tareas/toggle",
                axum::routing::post(api_tareas_toggle),
            )
            .with_state(estado);
        let _handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        puerto
    }

    async fn get(puerto: u16, ruta: &str) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", puerto))
            .await
            .unwrap_or_else(|e| panic!("conexión a 127.0.0.1:{puerto}{ruta}: {e}"));
        socket
            .write_all(
                format!(
                    "GET {ruta} HTTP/1.1\r\nHost: 127.0.0.1:{puerto}\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut respuesta = Vec::new();
        socket.read_to_end(&mut respuesta).await.unwrap();
        let texto = String::from_utf8_lossy(&respuesta).to_string();
        let (cabeceras, cuerpo) = texto.split_once("\r\n\r\n").unwrap_or((&texto, ""));
        let codigo: u16 = cabeceras
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cuerpo.to_string())
    }

    async fn post(puerto: u16, ruta: &str, token: &str, cuerpo: &str) -> (u16, String) {
        post_con_cabeceras(puerto, ruta, &[], token, cuerpo).await
    }

    async fn post_con_cabeceras(
        puerto: u16,
        ruta: &str,
        extra: &[(&str, &str)],
        token: &str,
        cuerpo: &str,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", puerto))
            .await
            .unwrap_or_else(|e| panic!("conexión a 127.0.0.1:{puerto}{ruta}: {e}"));
        // Cabeceras extra (p. ej. Origin) ANTES del separador CRLF final.
        let mut pet = format!(
            "POST {ruta} HTTP/1.1\r\nHost: 127.0.0.1:{puerto}\r\nContent-Type: application/json\r\nX-Session-Token: {token}\r\n"
        );
        for (k, v) in extra {
            pet.push_str(&format!("{k}: {v}\r\n"));
        }
        pet.push_str(&format!(
            "Connection: close\r\nContent-Length: {}\r\n\r\n{cuerpo}",
            cuerpo.len()
        ));
        socket.write_all(pet.as_bytes()).await.unwrap();
        let mut respuesta = Vec::new();
        socket.read_to_end(&mut respuesta).await.unwrap();
        let texto = String::from_utf8_lossy(&respuesta).to_string();
        let (cabeceras, cuerpo_resp) = texto.split_once("\r\n\r\n").unwrap_or((&texto, ""));
        let codigo: u16 = cabeceras
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cuerpo_resp.to_string())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn toggle_rechaza_csrf_y_origin() {
        const TOKEN: &str = "token-tareas-403";
        let puerto = arrancar_servidor_tareas(TOKEN).await;
        let cuerpo = r#"{"ruta":"\\X\\","nombre":"T","habilitar":false}"#;
        // Token inválido/vacío: 403 token_invalido.
        for token in ["incorrecto", ""] {
            let (codigo, texto) = post(puerto, "/api/sistema/tareas/toggle", token, cuerpo).await;
            assert_eq!(codigo, 403, "token «{token}» debe dar 403");
            let valor: Value = serde_json::from_str(&texto).unwrap();
            assert_eq!(valor["codigo"], "token_invalido");
        }
        // Origin externo con token válido: 403 origen_bloqueado.
        let (codigo, texto) = post_con_cabeceras(
            puerto,
            "/api/sistema/tareas/toggle",
            &[("Origin", "https://evil.example")],
            TOKEN,
            cuerpo,
        )
        .await;
        assert_eq!(codigo, 403, "Origin externo debe dar 403");
        let valor: Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(valor["codigo"], "origen_bloqueado");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn toggle_rechaza_validacion_y_bloquea_sistema() {
        const TOKEN: &str = "token-tareas-400";
        let puerto = arrancar_servidor_tareas(TOKEN).await;
        // Ruta sin «\» inicial: 400.
        let (codigo, _) = post(
            puerto,
            "/api/sistema/tareas/toggle",
            TOKEN,
            r#"{"ruta":"X\\","nombre":"T","habilitar":true}"#,
        )
        .await;
        assert_eq!(codigo, 400, "ruta sin «\\» inicial debe dar 400");
        // Nombre vacío: 400.
        let (codigo, _) = post(
            puerto,
            "/api/sistema/tareas/toggle",
            TOKEN,
            r#"{"ruta":"\\X\\","nombre":"","habilitar":true}"#,
        )
        .await;
        assert_eq!(codigo, 400, "nombre vacío debe dar 400");
        // «habilitar» no booleano: 400.
        let (codigo, _) = post(
            puerto,
            "/api/sistema/tareas/toggle",
            TOKEN,
            r#"{"ruta":"\\X\\","nombre":"T","habilitar":1}"#,
        )
        .await;
        assert_eq!(codigo, 400, "habilitar no booleano debe dar 400");
        // Tarea de \Microsoft\Windows\: 403 tarea_sistema (aunque el resto sea válido).
        let (codigo, texto) = post(
            puerto,
            "/api/sistema/tareas/toggle",
            TOKEN,
            r#"{"ruta":"\\Microsoft\\Windows\\TaskScheduler\\","nombre":"Registry","habilitar":false}"#,
        )
        .await;
        assert_eq!(codigo, 403, "tarea de Windows debe dar 403");
        let valor: Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(valor["codigo"], "tarea_sistema");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn listado_get_ok_y_sin_tareas_de_sistema_por_defecto() {
        const TOKEN: &str = "token-tareas-200";
        let puerto = arrancar_servidor_tareas(TOKEN).await;
        // PowerShell real: 200 + ok:true y (por defecto) ninguna tarea de sistema.
        let (codigo, texto) = get(puerto, "/api/sistema/tareas").await;
        assert_eq!(codigo, 200, "GET de tareas debe dar 200");
        let valor: Value = serde_json::from_str(&texto).unwrap();
        assert_eq!(valor["ok"], true, "GET debe devolver ok:true");
        // ?incluir_sistema=1 debe devolver MÁS tareas (las de Windows incluidas).
        let (codigo2, texto2) = get(puerto, "/api/sistema/tareas?incluir_sistema=1").await;
        assert_eq!(codigo2, 200);
        let valor2: Value = serde_json::from_str(&texto2).unwrap();
        let con_sistema = valor2["tareas"].as_array().unwrap();
        assert!(
            con_sistema
                .iter()
                .any(|t| t["es_sistema"].as_bool() == Some(true)),
            "?incluir_sistema=1 debe incluir \\Microsoft\\Windows\\ ({} vs {})",
            con_sistema.len(),
            valor["tareas"].as_array().unwrap().len()
        );
        let tareas = valor["tareas"].as_array().expect("tareas: arreglo");
        assert!(
            tareas
                .iter()
                .all(|t| t["es_sistema"].as_bool() == Some(false)),
            "el listado por defecto no incluye \\Microsoft\\Windows\\"
        );
        for t in tareas {
            for clave in [
                "ruta",
                "nombre",
                "id_completo",
                "estado",
                "habilitada",
                "autor",
                "ultima_ejecucion",
                "ultimo_resultado",
                "proxima_ejecucion",
                "es_sistema",
                "requiere_admin",
            ] {
                assert!(t.get(clave).is_some(), "falta la clave {clave}");
            }
        }
    }
}
