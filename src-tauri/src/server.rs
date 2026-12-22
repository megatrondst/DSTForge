//! DSTForge v2.0.0 — micro-servidor local (axum) 100% compatible con el
//! frontend embebido de DSTForge v1.x (`templates/index.html` + `static/app.js`).
//!
//! El servidor escucha SOLO en `127.0.0.1` con puerto efímero (`:0`, el SO
//! asigna uno libre) y sirve:
//!   - el frontend embebido en el binario (include_str!/include_bytes!):
//!     `/`, `/index.html`, `/static/*`, `/favicon.ico`;
//!   - la API de solo lectura que consume `static/app.js`:
//!     `/heartbeat`, `/api/info`, `/api/datos/info`, `/api/datos/log`,
//!     `/api/ultimo_escaneo`, `/api/historial`.
//!
//! Seguridad (igual que `limpieza.py`): token CSRF por sesión inyectado en el
//! HTML (`__SESSION_TOKEN__`) y servido de vuelta en la cabecera
//! `X-Session-Token`; las rutas estáticas solo resuelven nombres embebidos
//! (sin path traversal).

use axum::extract::Request;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::Arc;

// v2.2 I9: los seis módulos que antes se declaraban aquí con `#[path]`
// (sistema, actualizaciones, ajustes, reportes, almacenamiento y ui_prefs)
// ahora viven en `main.rs` junto al resto; server.rs los alcanza por crate.
use crate::actualizaciones;
use crate::ajustes;
use crate::almacenamiento;
use crate::api_limpieza;
use crate::config;
use crate::diagnostico;
use crate::instantaneas;
use crate::nvme_smart;
use crate::procesos;
use crate::red;
use crate::reportes;
use crate::scan::{EstadoEscaneo, Lanzar};
use crate::sistema;
use crate::tareas;
use crate::ui_prefs;
use crate::versiones;
use crate::winsat;

// ---------------------------------------------------------------------------
// Assets embebidos en el binario (ejecutable 100% autocontenido)
// ---------------------------------------------------------------------------

/// Plantilla principal con el marcador `__SESSION_TOKEN__` que se sustituye.
pub const INDEX_HTML: &str = include_str!("../../assets/templates/index.html");
/// Frontend JavaScript: punto de entrada y arranque de la interfaz.
pub const APP_JS: &str = include_str!("../../assets/static/app.js");
/// Módulos JavaScript por dominio (v2.3.1 lote 6), cargados en orden
/// determinista tras `/static/i18n.js` y antes de `/static/app.js`.
pub const JS_CORE: &str = include_str!("../../assets/static/js/core.js");
pub const JS_RESUMEN: &str = include_str!("../../assets/static/js/resumen.js");
pub const JS_RED: &str = include_str!("../../assets/static/js/red.js");
pub const JS_SISTEMA: &str = include_str!("../../assets/static/js/sistema.js");
pub const JS_ACTUALIZACIONES: &str = include_str!("../../assets/static/js/actualizaciones.js");
pub const JS_AJUSTES: &str = include_str!("../../assets/static/js/ajustes.js");
/// Diccionarios de traducciones (v2.2 lote 6a): extraídos de `app.js` a JSON
/// y embebidos aquí. Se sirven como `/static/i18n.js` (script síncrono previo
/// a `app.js`, que consume `globalThis.I18N`) — cero carreras y cero FOUT.
pub const I18N_ES_JSON: &str = include_str!("../../assets/static/i18n/es.json");
pub const I18N_EN_JSON: &str = include_str!("../../assets/static/i18n/en.json");
/// Hoja de estilos (fondo transparente para el Acrylic real de Windows 11).
pub const STYLE_CSS: &str = include_str!("../../assets/static/style.css");
/// Icono de la app (favicon + bandeja).
pub const DSTFORGE_ICO: &[u8] = include_bytes!("../../assets/static/dstforge.ico");
/// Logo PNG de la barra superior.
pub const DSTFORGE_LOGO_PNG: &[u8] = include_bytes!("../../assets/static/dstforge_logo.png");

/// Logos de aplicaciones (winget id → bytes), embebidos uno a uno: la pestaña
/// «Aplicaciones y juegos» de app.js pide `/static/icons/<winget-id>.svg|png`
/// con fallback onerror, pero así se sirven 100% offline (misma lista que
/// `static/icons/` de DSTForge v1.7.0, empaquetada por packaging/dstforge.spec).
macro_rules! icono_app {
    ($nombre:literal) => {
        (
            $nombre,
            include_bytes!(concat!("../../assets/static/icons/", $nombre)),
        )
    };
}

/// Tabla de iconos embebidos: `(nombre-de-archivo, bytes)`.
pub const ICONOS_APPS: &[(&str, &[u8])] = &[
    icono_app!("7zip.7zip.svg"),
    icono_app!("AMDNR.png"),
    icono_app!("Anomaly.OpenCode.svg"),
    icono_app!("Anthropic.Claude.svg"),
    icono_app!("Brave.Brave.svg"),
    icono_app!("Clipchamp.Clipchamp.svg"),
    icono_app!("DEVCOM.Lua.svg"),
    icono_app!("Discord.Discord.svg"),
    icono_app!("EclipseAdoptium.Temurin.21.JRE.svg"),
    icono_app!("ElementLabs.LMStudio.svg"),
    icono_app!("EpicGames.EpicGamesLauncher.svg"),
    icono_app!("Git.Git.svg"),
    icono_app!("Google.Antigravity.svg"),
    icono_app!("Google.Chrome.svg"),
    icono_app!("Google.GeminiDesktop.svg"),
    icono_app!("ImputNet.Helium.svg"),
    icono_app!("JRSoftware.InnoSetup.png"),
    icono_app!("Microsoft.BingNews.svg"),
    icono_app!("Microsoft.BingWeather.svg"),
    icono_app!("Microsoft.Copilot.svg"),
    icono_app!("Microsoft.Getstarted.svg"),
    icono_app!("Microsoft.MicrosoftSolitaireCollection.svg"),
    icono_app!("Microsoft.People.svg"),
    icono_app!("Microsoft.PowerShell.png"),
    icono_app!("Microsoft.PowerToys.png"),
    icono_app!("Microsoft.Todos.svg"),
    icono_app!("Microsoft.VisualStudio.2022.BuildTools.svg"),
    icono_app!("Microsoft.VisualStudioCode.png"),
    icono_app!("Mozilla.Firefox.svg"),
    icono_app!("Niko1221.Strata.png"),
    icono_app!("Notepad++.Notepad++.svg"),
    icono_app!("OBSProject.OBSStudio.svg"),
    icono_app!("Ollama.Ollama.svg"),
    icono_app!("OpenAI.ChatGPT.svg"),
    icono_app!("OpenJS.NodeJS.LTS.svg"),
    icono_app!("Orbmu2k.nvidiaProfileInspector.ico"),
    icono_app!("Overwolf.CurseForge.svg"),
    icono_app!("Python.PythonInstallManager.svg"),
    icono_app!("RARLab.WinRAR.png"),
    icono_app!("REALiX.HWiNFO.png"),
    icono_app!("Rem0o.FanControl.png"),
    icono_app!("Roblox.RobloxStudio.svg"),
    icono_app!("Rustlang.Rustup.svg"),
    icono_app!("Valve.Steam.svg"),
    icono_app!("VideoLAN.VLC.svg"),
    icono_app!("voidtools.Everything.png"),
    icono_app!("Wagnardsoft.DisplayDriverUninstaller.png"),
];

// ---------------------------------------------------------------------------
// Estado compartido
// ---------------------------------------------------------------------------

/// Estado del servidor: token CSRF de la sesión, puerto real de escucha y
/// estado compartido del escaneo (lo consulta el hilo de fondo y los
/// handlers `/api/scan`, `/api/status` y `/api/results`).
#[derive(Clone)]
pub struct EstadoServidor {
    /// Token CSRF generado por sesión (uuid v4), equivalente a
    /// `_SESSION_TOKEN = secrets.token_urlsafe(32)` de `limpieza.py`.
    pub token: String,
    /// Puerto real asignado por el SO (bind a `127.0.0.1:0`).
    pub puerto: u16,
    /// Estado del escaneo de almacenamiento en segundo plano.
    pub escaneo: Arc<EstadoEscaneo>,
}

/// Middleware global de validación de `Host` para las rutas `/api/*`
/// (IMP-01: cierre de DNS rebinding en GET sensibles como `/api/datos/log`,
/// `/api/sistema/reporte`, `/api/config/exportar` o `/api/red/wifi`).
///
/// Sólo se aceptan `127.0.0.1:{puerto}` o `localhost:{puerto}` (sin importar
/// mayúsculas/minúsculas). Cualquier otro `Host` (o ausente) → 403 JSON
/// `{ok: false, codigo: "host_no_permitido", error: ..., params: {host}}`
/// (v2.2 lote 7: código y parámetros estructurados para i18n del frontend).
/// Las rutas fuera de
/// `/api/*` (`/`, `/static/*`, `/heartbeat`, `/favicon.ico`) pasan sin
/// cambio; los POST siguen validándose además con `seguridad_post` (token
/// CSRF + Origin), este guard actúa como primera línea para TODAS las
/// rutas `/api/*` (GET y POST).
async fn guard_host(
    State(estado): State<Arc<EstadoServidor>>,
    req: Request,
    next: Next,
) -> Response {
    if !req.uri().path().starts_with("/api/") {
        return next.run(req).await;
    }
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let puerto = estado.puerto;
    if host == format!("127.0.0.1:{puerto}") || host == format!("localhost:{puerto}") {
        return next.run(req).await;
    }
    crate::api_common::json_resp_codigo(
        403,
        json!({
            "ok": false,
            "codigo": "host_no_permitido",
            "error": format!("Host no permitido: {host}"),
            "params": { "host": host },
        }),
    )
}

/// Crea el router axum con todas las rutas base de DSTForge v2.0.0.
pub fn crear_router(estado: Arc<EstadoServidor>) -> Router {
    Router::new()
        .route("/", get(raiz))
        .route("/index.html", get(raiz))
        .route("/heartbeat", get(heartbeat))
        .route("/favicon.ico", get(favicon))
        .route("/static/{*recurso}", get(recurso_estatico))
        .route("/static/js/{modulo}", get(recurso_js_modulo))
        .route("/static/icons/{*icono}", get(icono_app_recurso))
        .route("/api/info", get(api_info))
        .route("/api/datos/info", get(api_datos_info))
        .route("/api/datos/log", get(api_datos_log))
        .route("/api/ultimo_escaneo", get(api_ultimo_escaneo))
        .route("/api/historial", get(api_historial))
        // v2.2 lote 8: instantáneas «Antes / Después» del Resumen
        // (dstforge_snapshots.json, archivo propio del historial de escaneos).
        .route(
            "/api/instantaneas",
            get(instantaneas::api_listar).post(instantaneas::api_capturar),
        )
        .route("/api/instantaneas/limpiar", post(instantaneas::api_limpiar))
        // v2.0.x: preferencias de interfaz persistidas (GET lee; POST hace una
        // actualización PARCIAL validada estrictamente y aplica en vivo el
        // efecto Acrylic de DWM cuando cambia `transparencia`).
        .route(
            "/api/ui/preferencias",
            get(api_ui_preferencias).post(api_ui_preferencias_post),
        )
        .route("/api/scan", post(api_scan))
        .route("/api/status", get(api_status))
        .route("/api/results", get(api_results))
        // Limpieza (api_limpieza.rs): borrado por allowlist + utilidades.
        .route("/api/clean", post(api_limpieza::api_clean))
        .route("/api/open_location", post(api_limpieza::api_open_location))
        .route(
            "/api/datos/abrir_carpeta",
            post(api_limpieza::api_datos_abrir_carpeta),
        )
        .route(
            "/api/copy_clipboard",
            post(api_limpieza::api_copy_clipboard),
        )
        .route(
            "/api/limpieza/papelera_archivo",
            post(api_limpieza::api_papelera_archivo),
        )
        .route("/api/apps/restos", post(api_limpieza::api_apps_restos))
        .route(
            "/api/limpieza/auditor_ia",
            get(api_limpieza::api_auditor_ia),
        )
        .route(
            "/api/limpieza/instaladores_olvidados",
            get(api_limpieza::api_instaladores_olvidados),
        )
        // Sistema (procesos.rs / diagnostico.rs): monitor de procesos,
        // servicios, diagnóstico y elevación UAC opcional.
        .route("/api/sistema/procesos", get(procesos::api_procesos))
        .route(
            "/api/sistema/procesos/terminar",
            post(procesos::api_terminar),
        )
        .route("/api/sistema/servicios", get(procesos::api_servicios))
        .route(
            "/api/sistema/servicios/reiniciar",
            post(procesos::api_reiniciar_servicio),
        )
        .route(
            "/api/sistema/diagnostico",
            get(diagnostico::api_diagnostico),
        )
        .route("/api/sistema/elevar", post(diagnostico::api_elevar))
        // Bloque 3A: salud de discos (NVMe SMART nativo), red completa y
        // evaluación WinSAT.
        .route("/api/sistema/discos", get(nvme_smart::api_discos))
        .route("/api/sistema/winsat", get(winsat::api_winsat))
        .route(
            "/api/sistema/winsat/ejecutar",
            post(winsat::api_winsat_ejecutar),
        )
        .route("/api/red/info", get(red::api_info))
        .route("/api/red/wifi", get(red::api_wifi))
        .route("/api/red/dns", get(red::api_dns))
        .route("/api/red/puertos", get(red::api_puertos))
        .route("/api/red/ip_publica", get(red::api_ip_publica))
        .route("/api/red/estabilidad", get(red::api_estabilidad))
        .route("/api/red/tracert", post(red::api_tracert))
        // Bloque 3B: cierre de limpieza (inicio/mantenimiento/rescate),
        // actualizaciones winget y ajustes del sistema.
        .route("/api/sistema/inicio", get(sistema::api_inicio))
        .route(
            "/api/sistema/inicio/toggle",
            post(sistema::api_inicio_toggle),
        )
        .route(
            "/api/sistema/mantenimiento/estado",
            get(sistema::api_mantenimiento_estado),
        )
        .route(
            "/api/sistema/mantenimiento/iniciar",
            post(sistema::api_mantenimiento_iniciar),
        )
        .route("/api/sistema/rescate", post(sistema::api_rescate))
        .route(
            "/api/sistema/estado_gaming",
            get(sistema::api_estado_gaming),
        )
        // v2.4: gestor del Programador de tareas (listado + habilitar/
        // deshabilitar con respaldo reversible en dstforge_tareas_backup.json).
        .route("/api/sistema/tareas", get(tareas::api_tareas))
        .route(
            "/api/sistema/tareas/toggle",
            post(tareas::api_tareas_toggle),
        )
        .route(
            "/api/actualizaciones/listar",
            get(actualizaciones::api_listar),
        )
        .route(
            "/api/actualizaciones/estado",
            get(actualizaciones::api_estado),
        )
        .route(
            "/api/actualizaciones/actualizar",
            post(actualizaciones::api_actualizar),
        )
        .route(
            "/api/actualizaciones/instalar",
            post(actualizaciones::api_instalar),
        )
        .route(
            "/api/actualizaciones/cancelar",
            post(actualizaciones::api_cancelar),
        )
        .route(
            "/api/actualizaciones/recomendadas",
            get(actualizaciones::api_recomendadas),
        )
        .route(
            "/api/actualizaciones/drivers",
            get(actualizaciones::api_drivers),
        )
        // v2.0.x: apertura del portal oficial del fabricante (auditor de
        // drivers) vía ShellExecuteW «open» + whitelist estricta del catálogo.
        .route(
            "/api/actualizaciones/abrir_url",
            post(actualizaciones::api_abrir_url),
        )
        // v2.0.x: AMDNR Launcher portable (descarga directa desde GitHub).
        .route(
            "/api/actualizaciones/amdnr/estado",
            get(actualizaciones::api_amdnr_estado),
        )
        .route(
            "/api/actualizaciones/amdnr/descargar",
            post(actualizaciones::api_amdnr_descargar),
        )
        .route(
            "/api/actualizaciones/amdnr/abrir",
            post(actualizaciones::api_amdnr_abrir),
        )
        .route(
            "/api/actualizaciones/amdnr/abrir_carpeta",
            post(actualizaciones::api_amdnr_abrir_carpeta),
        )
        .route("/api/ajustes/estado", get(ajustes::api_estado))
        .route("/api/ajustes/energia/plan", post(ajustes::api_energia_plan))
        .route(
            "/api/ajustes/energia/desbloquear_maximo",
            post(ajustes::api_energia_desbloquear),
        )
        .route(
            "/api/ajustes/energia/hibernacion",
            post(ajustes::api_energia_hibernacion),
        )
        .route(
            "/api/ajustes/energia/inicio_rapido",
            post(ajustes::api_energia_inicio_rapido),
        )
        .route("/api/ajustes/restauracion", get(ajustes::api_restauracion))
        .route(
            "/api/ajustes/restauracion/crear",
            post(ajustes::api_restauracion_crear),
        )
        .route(
            "/api/ajustes/restauracion/estado",
            get(ajustes::api_restauracion_estado),
        )
        // v2.0.x: atajo de 1 clic para el punto «DSTForge Respaldo».
        .route(
            "/api/ajustes/punto_restauracion",
            post(ajustes::api_punto_restauracion),
        )
        .route(
            "/api/ajustes/tweaks/toggle",
            post(ajustes::api_tweaks_toggle),
        )
        .route(
            "/api/ajustes/tweaks/restaurar_todo",
            post(ajustes::api_tweaks_restaurar_todo),
        )
        // v2.3: perfiles reversibles de 1 clic (catálogo cerrado sobre TWEAKS).
        .route("/api/ajustes/perfiles", get(ajustes::api_ajustes_perfiles))
        .route(
            "/api/ajustes/perfiles/aplicar",
            post(ajustes::api_ajustes_perfiles_aplicar),
        )
        // v2.3: exportar/importar configuración versionada (.json).
        .route("/api/config/exportar", get(ajustes::api_config_exportar))
        .route("/api/config/importar", post(ajustes::api_config_importar))
        .route("/api/ajustes/bloatware", get(ajustes::api_bloatware))
        .route(
            "/api/ajustes/bloatware/quitar",
            post(ajustes::api_bloatware_quitar),
        )
        .route(
            "/api/ajustes/bloatware/reinstalar",
            post(ajustes::api_bloatware_reinstalar),
        )
        // Bloque 3C: reporte de diagnóstico exportable, análisis de
        // almacenamiento, acciones de red/DNS, respaldos y deshacer global.
        .route("/api/sistema/reporte", get(reportes::api_reporte))
        .route("/api/datos/exportar_respaldos", get(api_exportar_respaldos))
        .route(
            "/api/datos/exportar_entorno_ia",
            get(api_exportar_entorno_ia),
        )
        .route(
            "/api/datos/deshacer_todo",
            post(api_limpieza::api_deshacer_todo),
        )
        .route(
            "/api/almacenamiento/pesados",
            get(almacenamiento::api_pesados).post(almacenamiento::api_pesados_iniciar),
        )
        .route(
            "/api/almacenamiento/duplicados",
            get(almacenamiento::api_duplicados).post(almacenamiento::api_duplicados_iniciar),
        )
        .route(
            "/api/almacenamiento/duplicados/papelera",
            post(almacenamiento::api_duplicados_papelera),
        )
        .route(
            "/api/almacenamiento/papelera",
            post(almacenamiento::api_papelera_restos),
        )
        .route("/api/red/accion", post(red::api_accion))
        .route("/api/red/dns_aplicar", post(red::api_dns_aplicar))
        .route("/api/red/dns_restaurar", post(red::api_dns_restaurar))
        // v2.5: comprobación MANUAL de nuevas versiones en GitHub Releases.
        // NUNCA se llama al arrancar ni en segundo plano: sólo cuando el
        // usuario pulsa «Comprobar actualizaciones» en Ajustes.
        .route(
            "/api/app/comprobar_actualizacion",
            post(versiones::api_comprobar_actualizacion),
        )
        .route("/api/app/abrir_release", post(versiones::api_abrir_release))
        .route(
            "/api/app/aplicar_actualizacion",
            post(versiones::api_aplicar_actualizacion),
        )
        // v2.2 lote 7: 404 estructurado para rutas no declaradas (antes el
        // 404 genérico de axum, sin JSON): código + parámetro i18n.
        .fallback(fallback_404)
        .with_state(estado.clone())
        // IMP-01: validación global de `Host` en TODAS las rutas `/api/*`
        // (cierre de DNS rebinding; los POST siguen pasando por seguridad_post).
        .layer(middleware::from_fn_with_state(estado, guard_host))
}

// ---------------------------------------------------------------------------
// Frontend embebido
// ---------------------------------------------------------------------------

/// `GET /` e `GET /index.html`: HTML con el token CSRF y la insignia de
/// versión inyectados (equivale a `_obtener_pagina()`).
///
/// v2.0.x: el estado de administrador YA NO se inyecta aquí. El topbar lo
/// pinta el frontend desde GET /api/info (`admin`/`es_admin`), porque la
/// insignia debe poder aparecer/quitar sin recargar la página tras un
/// relanzamiento elevado.
async fn raiz(State(estado): State<Arc<EstadoServidor>>) -> Response {
    let mut html = INDEX_HTML.replace("__SESSION_TOKEN__", &estado.token);
    // Insignia de versión dentro del div .brand (tras el logo, antes de
    // cerrar el div).
    let insignia = format!(
        " <span class=\"badge version\">v{}</span>",
        config::APP_VERSION
    );
    if let Some(pos_apertura) = html.find("<div class=\"brand\">") {
        if let Some(rel_cierre) = html[pos_apertura..].find("</div>") {
            html.insert_str(pos_apertura + rel_cierre, &insignia);
        }
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::HeaderName::from_static("content-security-policy"),
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' blob:; frame-ancestors 'none'; base-uri 'self'; object-src 'none'",
            ),
            (
                header::HeaderName::from_static("x-content-type-options"),
                "nosniff",
            ),
            (header::HeaderName::from_static("referrer-policy"), "no-referrer"),
            (header::HeaderName::from_static("cache-control"), "no-store"),
        ],
        html,
    )
        .into_response()
}

/// `GET /heartbeat`: señal de vida del frontend (app.js la consulta cada 5 s).
async fn heartbeat() -> impl IntoResponse {
    Json(json!({ "ok": true }))
}

/// Fallback 404 del router (v2.2 lote 7): cualquier ruta no declarada
/// devuelve JSON estructurado `{error, codigo: "ruta_no_encontrada",
/// params: {ruta}}` en vez del 404 plano de axum. El frontend lo traduce con
/// `be_ruta_no_encontrada` y el español queda como fallback.
async fn fallback_404(uri: axum::http::Uri) -> Response {
    let ruta = uri.path().to_string();
    crate::api_common::json_error_codigo_params(
        404,
        "ruta_no_encontrada",
        &format!("Ruta no encontrada: {ruta}"),
        json!({ "ruta": ruta }),
    )
}

/// `GET /favicon.ico`: sirve el ícono embebido (evita el 404 en la consola).
async fn favicon() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/x-icon"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        DSTFORGE_ICO,
    )
        .into_response()
}

/// `GET /static/*`: recursos estáticos embebidos. Solo se resuelven los
/// nombres conocidos (style.css, app.js, i18n.js, dstforge.ico,
/// dstforge_logo.png); cualquier otra ruta devuelve 404 — sin path traversal
/// posible.
async fn recurso_estatico(
    State(estado): State<Arc<EstadoServidor>>,
    axum::extract::Path(recurso): axum::extract::Path<String>,
) -> Response {
    // Normaliza: descarta segmentos vacíos/puntuales y subdirectorios.
    let nombre = recurso
        .split('/')
        .rfind(|s| !s.is_empty() && *s != "." && *s != "..")
        .unwrap_or("");
    let (tipo, datos): (&str, Vec<u8>) = match nombre {
        "style.css" => ("text/css; charset=utf-8", STYLE_CSS.as_bytes().to_vec()),
        "app.js" => (
            "application/javascript; charset=utf-8",
            APP_JS.as_bytes().to_vec(),
        ),
        // v2.2 lote 6a: diccionarios I18N embebidos servidos como script
        // síncrono que define `window.I18N` antes de que cargue `app.js`.
        "i18n.js" => (
            "application/javascript; charset=utf-8",
            format!("window.I18N={{\"es\":{I18N_ES_JSON},\"en\":{I18N_EN_JSON}}};").into_bytes(),
        ),
        "dstforge.ico" => ("image/x-icon", DSTFORGE_ICO.to_vec()),
        "dstforge_logo.png" => ("image/png", DSTFORGE_LOGO_PNG.to_vec()),
        _ => {
            // v2.2 lote 7: código estructurado + parámetro para i18n del
            // frontend (`be_recurso_no_encontrado` interpola `{recurso}`).
            return crate::api_common::json_error_codigo_params(
                404,
                "recurso_no_encontrado",
                &format!("Recurso no encontrado: /static/{nombre}"),
                json!({ "recurso": nombre }),
            );
        }
    };
    let _ = estado; // el estado se conserva para futuras variantes por sesión
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, tipo),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        datos,
    )
        .into_response()
}

/// `GET /static/js/{modulo}`: módulos JavaScript por dominio embebidos
/// (v2.3.1 lote 6). Allowlist cerrada exacta sobre los 6 módulos; cualquier
/// otro nombre o intento de path traversal devuelve 404 estructurado
/// (`recurso_no_encontrado`).
async fn recurso_js_modulo(axum::extract::Path(modulo): axum::extract::Path<String>) -> Response {
    let contenido = match modulo.as_str() {
        "core.js" => JS_CORE,
        "resumen.js" => JS_RESUMEN,
        "red.js" => JS_RED,
        "sistema.js" => JS_SISTEMA,
        "actualizaciones.js" => JS_ACTUALIZACIONES,
        "ajustes.js" => JS_AJUSTES,
        _ => {
            return crate::api_common::json_error_codigo_params(
                404,
                "recurso_no_encontrado",
                &format!("Recurso no encontrado: /static/js/{modulo}"),
                json!({ "recurso": modulo }),
            );
        }
    };
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        contenido,
    )
        .into_response()
}

/// `GET /static/icons/{*icono}`: logo de aplicación embebido (ICONOS_APPS).
/// Content-Type según extensión (.svg → image/svg+xml, .png → image/png,
/// .ico → image/x-icon) y `Cache-Control: no-cache` para que un .exe nuevo
/// sirva logos nuevos. Cualquier otro nombre devuelve 404 (sin path
/// traversal posible: solo se busca el nombre exacto en la tabla embebida).
async fn icono_app_recurso(axum::extract::Path(icono): axum::extract::Path<String>) -> Response {
    let nombre = icono
        .split('/')
        .rfind(|s| !s.is_empty() && *s != "." && *s != "..")
        .unwrap_or("");
    let Some((_, datos)) = ICONOS_APPS.iter().find(|(n, _)| *n == nombre) else {
        // v2.2 lote 7: código estructurado + parámetro para i18n del frontend.
        return crate::api_common::json_error_codigo_params(
            404,
            "recurso_no_encontrado",
            &format!("Recurso no encontrado: /static/icons/{nombre}"),
            json!({ "recurso": nombre }),
        );
    };
    let tipo = if nombre.ends_with(".png") {
        "image/png"
    } else if nombre.ends_with(".ico") {
        "image/x-icon"
    } else {
        "image/svg+xml"
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, tipo),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        datos.to_vec(),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// API de solo lectura (contratos idénticos a DSTForge v1.7.0)
// ---------------------------------------------------------------------------

/// `GET /api/info`: versión, puerto activo y privilegios.
/// v2.0.x: `admin` y `es_admin` son el MISMO valor (config::es_admin(),
/// TokenElevation Win32); el alias facilita al frontend leer el campo con
/// el nombre canónico.
async fn api_info(State(estado): State<Arc<EstadoServidor>>) -> impl IntoResponse {
    let admin = config::es_admin();
    Json(json!({
        "ok": true,
        "app": "DSTForge",
        "version": config::APP_VERSION,
        "puerto": estado.puerto,
        "admin": admin,
        "es_admin": admin,
        "dry_run": false,
    }))
}

/// `GET /api/datos/info`: carpeta de datos activa, modo y archivos detectados.
async fn api_datos_info() -> impl IntoResponse {
    let directorio = config::directorio_datos();
    let mut archivos: Vec<String> = Vec::new();
    for nombre in config::ARCHIVOS_DATOS {
        if directorio.join(nombre).is_file() {
            archivos.push(nombre.to_string());
        }
    }
    if config::ruta_carpeta_startup_disabled().is_dir() {
        archivos.push(format!("{}/", config::CARPETA_STARTUP_DISABLED));
    }
    Json(json!({
        "ok": true,
        "ruta": directorio.to_string_lossy(),
        "modo": config::modo_datos(),
        "archivos": archivos,
    }))
}

/// Ventana mínima de bytes leída desde el final del log (v2.1.1 IMP-10). Se
/// amplía por bloques solo si no reúne las líneas pedidas.
const LOG_TAIL_MIN: u64 = 256 * 1024;

/// Líneas que muestra el visor de registro.
const LOG_LINEAS: usize = 200;

/// Lee la COLA de `ruta` sin cargar el archivo completo: abre el archivo y
/// lee desde `SeekFrom::End` una ventana de hasta `LOG_TAIL_MIN` bytes. Si la
/// ventana no contiene `max_lineas` líneas completas, se amplía (x4) hasta
/// reunir la cantidad pedida o cubrir todo el archivo.
///
/// La primera línea de una ventana parcial (la que queda a media línea) se
/// descarta, y el UTF-8 se decodifica con `from_utf8_lossy` (un corte en mitad
/// de un carácter multibyte no puede romper la respuesta).
fn leer_ultimas_lineas(ruta: &std::path::Path, max_lineas: usize) -> std::io::Result<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut archivo = std::fs::File::open(ruta)?;
    let tam = archivo.metadata()?.len();
    if tam == 0 {
        return Ok(Vec::new());
    }
    let mut ventana: u64 = LOG_TAIL_MIN.min(tam);
    loop {
        let mut buf = vec![0u8; ventana as usize];
        archivo.seek(SeekFrom::End(-(ventana as i64)))?;
        archivo.read_exact(&mut buf)?;
        let texto = String::from_utf8_lossy(&buf).into_owned();
        let partes: Vec<&str> = texto.split('\n').collect();
        // Con ventana parcial la primera línea puede estar truncada: fuera.
        let cuerpo: &[&str] = if ventana >= tam {
            &partes[..]
        } else {
            &partes[1..]
        };
        let mut cuerpo = cuerpo;
        // Un archivo que termina en salto de línea no tiene esa línea final.
        if cuerpo.len() > 1 && cuerpo[cuerpo.len() - 1].is_empty() {
            cuerpo = &cuerpo[..cuerpo.len() - 1];
        }
        let mut lineas: Vec<String> = cuerpo
            .iter()
            .rev()
            .take(max_lineas)
            .map(|s| s.trim_end_matches('\r').to_string())
            .collect();
        lineas.reverse();
        if lineas.len() >= max_lineas || ventana >= tam {
            return Ok(lineas);
        }
        let ampliada = (ventana * 4).min(tam);
        if ampliada <= ventana {
            return Ok(lineas);
        }
        ventana = ampliada;
    }
}

/// `GET /api/datos/log`: últimas 200 líneas de `dstforge_log.txt`.
/// Si el log no existe o es ilegible: `existe: false` con 200 (nunca 500).
///
/// v2.1.1 (IMP-10): se lee solo la cola del archivo (`leer_ultimas_lineas`)
/// en lugar de volcar el log completo en memoria.
async fn api_datos_log() -> impl IntoResponse {
    let ruta_log = config::ruta_log();
    let mut lineas: Vec<String> = Vec::new();
    let mut existe = ruta_log.is_file();
    if existe {
        match leer_ultimas_lineas(&ruta_log, LOG_LINEAS) {
            Ok(leidas) => lineas = leidas,
            Err(_) => existe = false, // ilegible: se informa como ausente
        }
    }
    Json(json!({
        "ok": true,
        "ruta": ruta_log.to_string_lossy(),
        "lineas": lineas,
        "existe": existe,
    }))
}

/// `GET /api/datos/exportar_respaldos`: .zip generado en memoria con los
/// respaldos existentes. Si aún no hay ningún respaldo, se responde 404 con
/// un JSON claro: el frontend lo muestra como un aviso discreto en la
/// tarjeta «Datos y respaldos» (más limpio que descargar un zip vacío).
async fn api_exportar_respaldos() -> Response {
    match config::zip_respaldos() {
        Some((datos, nombre)) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/zip"),
            );
            if let Ok(valor) =
                header::HeaderValue::from_str(&format!("attachment; filename=\"{nombre}\""))
            {
                headers.insert(header::CONTENT_DISPOSITION, valor);
            }
            (headers, datos).into_response()
        }
        None => crate::api_common::json_error(404, "Aún no hay respaldos que exportar"),
    }
}

/// `GET /api/datos/exportar_entorno_ia` (v1.7.0): respaldo post-formateo de
/// la configuración de IA local (OpenCode/Strata). Si no hay archivos que
/// respaldar, 404 con JSON claro (mismo criterio que exportar_respaldos).
async fn api_exportar_entorno_ia() -> Response {
    match config::exportar_respaldo_entorno_ia() {
        Some((datos, nombre)) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/zip"),
            );
            if let Ok(valor) =
                header::HeaderValue::from_str(&format!("attachment; filename=\"{nombre}\""))
            {
                headers.insert(header::CONTENT_DISPOSITION, valor);
            }
            (headers, datos).into_response()
        }
        None => crate::api_common::json_error(
            404,
            "No hay configs de IA que respaldar (OpenCode/Strata sin archivos)",
        ),
    }
}

/// `GET /api/ultimo_escaneo`: caché del último escaneo completo de discos.
/// `{"disponible": true, "timestamp", "datos"}` si existe y cumple el contrato;
/// `{"disponible": false}` si no existe o está corrupto (nunca 500).
async fn api_ultimo_escaneo() -> impl IntoResponse {
    match leer_json(&config::ruta_ultimo_escaneo()) {
        Some(valor) => {
            let valido = valor.is_object()
                && valor.get("datos").map(|d| d.is_object()).unwrap_or(false)
                && valor
                    .get("timestamp")
                    .map(|t| t.is_string())
                    .unwrap_or(false);
            if valido {
                Json(json!({
                    "disponible": true,
                    "timestamp": valor["timestamp"],
                    "datos": valor["datos"],
                }))
            } else {
                Json(json!({ "disponible": false }))
            }
        }
        None => Json(json!({ "disponible": false })),
    }
}

/// `GET /api/historial`: historial de escaneos (`dstforge_history.json`) para la
/// gráfica del Resumen. Devuelve `[]` si no existe o está corrupto. Se sirve
/// siempre a través del lector SANEARIZANTE de `scan` (normaliza las claves de
/// unidad `letra` a mayúsculas y persiste el saneamiento conservando todos los
/// registros): el lector JSON crudo podía servir claves antiguas en minúsculas
/// (`c:\`) que la gráfica mostraba como series duplicadas.
async fn api_historial() -> impl IntoResponse {
    let historial = crate::scan::leer_historial();
    Json(json!({ "ok": true, "historial": historial }))
}

// ---------------------------------------------------------------------------
// Preferencias de interfaz (v2.0.x): ui_prefs.json
// ---------------------------------------------------------------------------

/// Serializa las preferencias al objeto JSON con las 7 claves snake_case
/// (`idioma`, `posicion_pestanas`, `transparencia`, `modo_ui`, `auto_escanear`,
/// `bienvenida_vista` y `minimizar_a_bandeja`).
fn prefs_a_json(prefs: &ui_prefs::UiPrefs) -> Value {
    serde_json::to_value(prefs).unwrap_or_else(|_| json!({}))
}

/// `GET /api/ui/preferencias`: las 7 preferencias de interfaz persistidas.
/// Archivo ausente/corrupto → defaults explícitos (nunca 500). El frontend
/// lee `auto_escanear` SOLO desde aquí (nunca de localStorage) para decidir
/// el escaneo automático al arrancar.
async fn api_ui_preferencias() -> Response {
    crate::api_common::json_resp(prefs_a_json(&ui_prefs::cargar()))
}

/// `POST /api/ui/preferencias` `{...parcial}`: actualización PARCIAL — solo se
/// sobrescriben las claves PRESENTES en el cuerpo (las ausentes se conservan).
/// Validación estricta: valor fuera de su catálogo (`idioma` ∉ {es,en},
/// `posicion_pestanas` ∉ {arriba,izquierda}, `modo_ui` ∉ {normal,avanzado},
/// booleanos no bool, cuerpo no-objeto o JSON inválido) → 400 sin mutar el
/// estado. El guard `seguridad_post` aplica primero el gate CSRF (403 sin
/// token/origen válidos). Persistencia atómica (tmp+rename) y respuesta 200
/// con las preferencias actualizadas.
///
/// Si `transparencia` cambia, el efecto Acrylic de DWM se aplica/quita EN VIVO
/// sobre la ventana principal (HWND crudo en `crate::HWND_PRINCIPAL`, guardado
/// por `setup()`; 0 = ventana aún no creada → no-op): `true` →
/// `aplicar_acrylic_dwm`, `false` → `desactivar_acrylic_dwm` (el frontend
/// conmuta a la vez la clase `sin-transparencia` del tema sólido).
async fn api_ui_preferencias_post(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(denegada) = seguridad_post(&estado, &headers) {
        return denegada;
    }
    let valor: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => {
            // v2.2 lote 7: código estructurado (i18n del frontend con
            // `be_json_invalido`); `error` sigue como fallback en español.
            return crate::api_common::json_error_codigo(
                400,
                "json_invalido",
                "El cuerpo debe ser un objeto JSON válido",
            );
        }
    };
    let mut prefs = ui_prefs::cargar();
    if let Err(mensaje) = ui_prefs::actualizar(&mut prefs, &valor) {
        return crate::api_common::json_error(400, &mensaje);
    }
    if let Err(e) = ui_prefs::guardar(&prefs) {
        // v2.2 lote 7: detalle estructurado en `params` para interpolación.
        return crate::api_common::json_error_codigo_params(
            500,
            "prefs_error_guardar",
            &format!("No se pudo guardar ui_prefs.json: {e}"),
            json!({ "detalle": e.to_string() }),
        );
    }
    // Conmutación EN VIVO del efecto Acrylic (solo Windows).
    // SetWindowCompositionAttribute solo es seguro desde el hilo dueño del
    // HWND: desde el worker HTTP (sin bucle de mensajes) se bloquea esperando
    // la cola de la ventana, así que la llamada viaja al hilo principal con
    // `en_hilo_principal` y este handler responde de inmediato.
    #[cfg(windows)]
    {
        let hwnd = crate::HWND_PRINCIPAL.load(std::sync::atomic::Ordering::Relaxed);
        let activa = prefs.transparencia;
        // v2.5: la bandeja sigue EN VIVO la preferencia `minimizar_a_bandeja`
        // (se crea/oculta sin reiniciar la app). v2.2 lote 7: además recibe el
        // nuevo `idioma` para reflejar sus etiquetas EN VIVO sin recrear el
        // icono.
        let bandeja = prefs.minimizar_a_bandeja;
        let idioma = prefs.idioma;
        crate::en_hilo_principal(move || {
            if activa {
                crate::aplicar_acrylic_dwm(hwnd);
            } else {
                crate::desactivar_acrylic_dwm(hwnd);
            }
            crate::sincronizar_bandeja(bandeja, idioma);
        });
    }
    crate::api_common::json_resp(prefs_a_json(&prefs))
}

/// Lee y parsea un JSON UTF-8; devuelve `None` si no existe o está corrupto.
fn leer_json(ruta: &std::path::Path) -> Option<Value> {
    let texto = std::fs::read_to_string(ruta).ok()?;
    serde_json::from_str(&texto).ok()
}

// ---------------------------------------------------------------------------
// Flujo de escaneo (puerto de limpieza.py: /api/scan, /api/status, /api/results)
// ---------------------------------------------------------------------------

/// Valida la seguridad de un POST igual que `_seguridad_post()` de limpieza.py:
/// token de sesión, Host y Origin acotados al servidor local y Content-Type
/// JSON. Devuelve `None` si todo es correcto, o la respuesta 403 correspondiente.
///
/// v2.0.x: cada 403 incluye un campo `"codigo"` máquina-legible para que el
/// frontend distinga la causa sin parsear el mensaje:
///   * `"token_invalido"`   → falta o no coincide X-Session-Token.
///   * `"origen_bloqueado"` → Host/Origin/Content-Type no permitidos
///     (protección CSRF/DNS-rebinding; NO es un problema de permisos).
///
/// Los gates de elevación (ajustes HKLM, punto de restauración) devuelven
/// `"codigo": "requiere_admin"` desde sus propios handlers.
pub(crate) fn seguridad_post(estado: &EstadoServidor, headers: &HeaderMap) -> Option<Response> {
    let esperado_host = format!("127.0.0.1:{}", estado.puerto);
    let esperado_origin = format!("http://{}", esperado_host);

    let token = headers
        .get("x-session-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if token != estado.token {
        return Some(crate::api_common::json_error_codigo(
            403,
            "token_invalido",
            "Falta o no coincide el X-Session-Token",
        ));
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if host != esperado_host.to_lowercase() {
        return Some(crate::api_common::json_error_codigo(
            403,
            "origen_bloqueado",
            &format!("Host no permitido: {host}"),
        ));
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if origin.trim().to_lowercase() != esperado_origin.to_lowercase() {
            return Some(crate::api_common::json_error_codigo(
                403,
                "origen_bloqueado",
                &format!("Origin no permitido: {origin}"),
            ));
        }
    }
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if ctype != "application/json" {
        return Some(crate::api_common::json_error_codigo(
            403,
            "origen_bloqueado",
            "Content-Type debe ser application/json",
        ));
    }
    None
}

/// `POST /api/scan` `{modo: "discos"|"carpeta", ruta}`: lanza el escaneo en
/// segundo plano. Contratos idénticos a limpieza.py:
/// - ya en curso: 200 `{ok: true, mensaje: "Ya hay un escaneo en curso"}`;
/// - modo "carpeta" con ruta inexistente: 400 `{error: "No existe la ruta: …"}`;
/// - éxito: 200 `{ok: true}`.
async fn api_scan(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(respuesta) = seguridad_post(&estado, &headers) {
        return respuesta;
    }
    // Cuerpo tolerante: JSON inválido o vacío se trata como `{}` (modo discos).
    let cuerpo: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({}));
    let modo = cuerpo
        .get("modo")
        .and_then(Value::as_str)
        .unwrap_or("discos");
    let ruta = cuerpo.get("ruta").and_then(Value::as_str).unwrap_or("");

    match estado.escaneo.lanzar(modo, ruta) {
        Lanzar::Iniciado => Json(json!({ "ok": true })).into_response(),
        Lanzar::EnCurso => Json(json!({
            "ok": true,
            "mensaje": "Ya hay un escaneo en curso",
            // v2.2 lote 7: código estructurado (`be_escaneo_en_curso`).
            "codigo": "escaneo_en_curso",
        }))
        .into_response(),
        Lanzar::RutaInvalida(ruta) => {
            // v2.2 lote 7: código + parámetro estructurados (`be_ruta_no_encontrada`).
            crate::api_common::json_error_codigo_params(
                400,
                "ruta_no_encontrada",
                &format!("No existe la ruta: {ruta}"),
                json!({ "ruta": ruta }),
            )
        }
    }
}

/// `GET /api/status`: progreso del escaneo en curso (lo sondea app.js cada
/// 700 ms): `{running, elapsed, archivos, bytes, actual, error}`.
async fn api_status(State(estado): State<Arc<EstadoServidor>>) -> impl IntoResponse {
    Json(estado.escaneo.estado())
}

/// `GET /api/results`: resultado del último escaneo terminado:
/// `{listo, resultado, error}`.
async fn api_results(State(estado): State<Arc<EstadoServidor>>) -> impl IntoResponse {
    Json(estado.escaneo.resultados())
}

// ---------------------------------------------------------------------------
// Arranque del servidor
// ---------------------------------------------------------------------------

/// Bind a `127.0.0.1:0` y arranque del servidor axum sobre el runtime tokio
/// indicado. Devuelve el puerto real y el `JoinHandle` del servidor (para
/// cancelarlo al cerrar la app).
///
/// El bind se hace de forma ASÍNCRONA (`TcpListener::bind().await` vía
/// `block_on`): en este equipo, un socket creado con bind síncrono de std +
/// `from_std` acepta conexiones TCP a nivel de SO pero nunca sirve las
/// peticiones HTTP (ver histórico de debugging del smoke test).
pub fn iniciar(
    token: String,
    runtime: &tokio::runtime::Runtime,
) -> std::io::Result<(u16, tokio::task::JoinHandle<()>)> {
    let (listener, puerto) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let puerto = listener.local_addr()?.port();
        Ok::<(tokio::net::TcpListener, u16), std::io::Error>((listener, puerto))
    })?;

    let estado = Arc::new(EstadoServidor {
        token,
        puerto,
        escaneo: Arc::new(EstadoEscaneo::default()),
    });
    let app = crear_router(estado);

    let handle = runtime.spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("[dstforge] el servidor axum terminó con error: {err}");
        }
    });
    Ok((puerto, handle))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn html_embebido_tiene_marcador_token() {
        // El frontend embebido debe conservar el marcador que sustituye el
        // servidor (compatibilidad con static/app.js).
        assert!(INDEX_HTML.contains("__SESSION_TOKEN__"));
        assert!(INDEX_HTML.contains("meta name=\"session-token\""));
    }

    #[test]
    fn router_construye_sin_panic() {
        let estado = Arc::new(EstadoServidor {
            token: "prueba".to_string(),
            puerto: 1234,
            escaneo: Arc::new(EstadoEscaneo::default()),
        });
        let _router = crear_router(estado);
    }

    // -------------------------------------------------------------------------
    // Test de humo HTTP real: arranca el servidor en 127.0.0.1:0 y hace
    // peticiones GET manuales por TcpStream (sin dependencias extra).
    // -------------------------------------------------------------------------

    /// Inicia el servidor con un token dado y devuelve el puerto real.
    /// El `JoinHandle` se mantiene vivo mientras exista el runtime (el test
    /// termina => se cancela).
    async fn arrancar_servidor(token: &str) -> u16 {
        // Nota: bind asíncrono (NO std + from_std): en este equipo el bind
        // síncrono hace que el `connect` del cliente nunca despierte dentro
        // del mismo proceso (ver histórico de debugging).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let puerto = listener.local_addr().unwrap().port();
        let estado = Arc::new(EstadoServidor {
            token: token.to_string(),
            puerto,
            escaneo: Arc::new(EstadoEscaneo::default()),
        });
        let app = crear_router(estado);
        let _handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        puerto
    }

    /// Petición GET cruda por TcpStream con `Connection: close`; devuelve
    /// (código de estado, cuerpo).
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
            .and_then(|linea| linea.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cuerpo.to_string())
    }

    /// Petición GET cruda que conserva las cabeceras de respuesta (en
    /// minúsculas, como las emite hyper): devuelve (código, cabeceras).
    async fn get_cabeceras(puerto: u16, ruta: &str) -> (u16, String) {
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
        let (cabeceras, _) = texto.split_once("\r\n\r\n").unwrap_or((&texto, ""));
        let codigo: u16 = cabeceras
            .lines()
            .next()
            .and_then(|linea| linea.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cabeceras.to_ascii_lowercase())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn raiz_envia_las_4_cabeceras_de_seguridad() {
        const CSP: &str =
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                           img-src 'self' data: blob:; connect-src 'self' blob:; \
                           frame-ancestors 'none'; base-uri 'self'; object-src 'none'";
        let puerto = arrancar_servidor("token-cabeceras").await;
        let (codigo, cabeceras) = get_cabeceras(puerto, "/").await;
        assert_eq!(codigo, 200, "/ debe responder 200");
        // Las cabeceras llegan en minúsculas (hyper normaliza los nombres).
        assert!(
            cabeceras.contains(&format!("content-security-policy: {CSP}")),
            "/ debe enviar la CSP completa; cabeceras recibidas:\n{cabeceras}"
        );
        assert!(
            cabeceras.contains("x-content-type-options: nosniff"),
            "/ debe enviar X-Content-Type-Options: nosniff"
        );
        assert!(
            cabeceras.contains("referrer-policy: no-referrer"),
            "/ debe enviar Referrer-Policy: no-referrer"
        );
        assert!(
            cabeceras.contains("cache-control: no-store"),
            "/ debe enviar Cache-Control: no-store"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn smoke_test_rutas_y_api() {
        const TOKEN: &str = "token-de-prueba-123";
        let puerto = arrancar_servidor(TOKEN).await;

        // / : HTML con el token inyectado, insignia de versión y sin marcador.
        let (codigo, html) = get(puerto, "/").await;
        assert_eq!(codigo, 200, "/ debe responder 200");
        assert!(html.contains(TOKEN), "/ debe contener el token CSRF");
        assert!(
            html.contains("badge version"),
            "/ debe inyectar la insignia"
        );
        assert!(
            !html.contains("__SESSION_TOKEN__"),
            "el marcador debe sustituirse"
        );
        assert!(
            !html.contains("Modo administrador"),
            "el estado de administrador lo pinta el frontend desde /api/info, \
             el servidor ya no inyecta el badge"
        );

        // /index.html sirve el mismo HTML.
        let (codigo, _) = get(puerto, "/index.html").await;
        assert_eq!(codigo, 200, "/index.html debe responder 200");

        // /static/style.css: Acrylic azul oscuro real vía SetWindowCompositionAttribute
        // (v2.0.2): html Y body 100% transparentes (el tinte y el desenfoque los
        // pinta el DWM, no se duplica opacidad), cristal azul denso con blur SOLO
        // en la barra superior (.topbar/.tabs) y tarjetas en azul pizarra
        // translúcido sin backdrop-filter.
        let (codigo, css) = get(puerto, "/static/style.css").await;
        assert_eq!(codigo, 200);
        assert!(
            css.contains("color-scheme:dark"),
            "style.css debe forzar el esquema oscuro"
        );
        assert!(
            css.contains("background:transparent!important;background-color:transparent!important;background-image:none!important"),
            "html y body deben ser 100% transparentes para el Acrylic de Windows"
        );
        assert!(
            !css.contains("linear-gradient(160deg,rgba(10,25,52,.26)"),
            "body no debe llevar lavado azul propio (taparía el tinte Acrylic de Windows)"
        );
        assert!(
            css.contains("background:rgba(10,22,44,.86)"),
            ".topbar/.tabs deben usar el cristal azul oscuro denso"
        );
        assert!(
            css.contains("backdrop-filter:blur(14px) saturate(135%)"),
            ".topbar/.tabs deben tener blur para legibilidad al hacer scroll"
        );
        assert!(
            css.contains("background:rgba(14,28,52,.58)"),
            "las tarjetas/paneles deben usar azul pizarra translúcido"
        );
        assert_eq!(
            css.matches("backdrop-filter").count(),
            2,
            "solo .topbar y .tabs pueden usar backdrop-filter (las tarjetas no)"
        );

        // /static/app.js: 200 y contenido JS.
        let (codigo, js) = get(puerto, "/static/app.js").await;
        assert_eq!(codigo, 200);
        assert!(!js.is_empty(), "app.js no puede estar vacío");

        // Recurso desconocido: 404 (sin path traversal).
        let (codigo, _) = get(puerto, "/static/noexiste.ico").await;
        assert_eq!(codigo, 404, "/static/noexiste.ico debe dar 404");

        // /static/icons/<winget-id>.svg: logo embebido (200 + contenido).
        let (codigo, svg) = get(puerto, "/static/icons/7zip.7zip.svg").await;
        assert_eq!(
            codigo, 200,
            "/static/icons/7zip.7zip.svg debe responder 200"
        );
        assert!(svg.contains("<svg"), "el icono debe ser SVG embebido");
        let (codigo, _) = get(puerto, "/static/icons/No.Existe.svg").await;
        assert_eq!(codigo, 404, "icono desconocido debe dar 404");

        // /favicon.ico: 200 (icono embebido).
        let (codigo, _) = get(puerto, "/favicon.ico").await;
        assert_eq!(codigo, 200);

        // /heartbeat: {"ok": true}.
        let (codigo, cuerpo) = get(puerto, "/heartbeat").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["ok"], true);

        // /api/info: versión 2.0.0, puerto real y privilegios coherentes con
        // config::es_admin() (fuente única TokenElevation; `admin` y
        // `es_admin` son el mismo valor).
        let (codigo, cuerpo) = get(puerto, "/api/info").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["version"], "2.4.0");
        assert_eq!(valor["puerto"], puerto);
        assert_eq!(
            valor["admin"],
            Value::Bool(config::es_admin()),
            "/api/info admin debe coincidir con config::es_admin()"
        );
        assert_eq!(
            valor["es_admin"], valor["admin"],
            "el alias es_admin debe coincidir con admin"
        );

        // Endpoints de datos: 200 con las claves del contrato (nunca 500).
        let (codigo, cuerpo) = get(puerto, "/api/datos/info").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(valor["ruta"].is_string());
        assert!(valor["archivos"].is_array());

        let (codigo, cuerpo) = get(puerto, "/api/datos/log").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(valor["existe"].is_boolean());
        assert!(valor["lineas"].is_array());

        let (codigo, cuerpo) = get(puerto, "/api/ultimo_escaneo").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(valor["disponible"].is_boolean());

        let (codigo, cuerpo) = get(puerto, "/api/historial").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(valor["historial"].is_array());

        // /api/status: contrato del escaneo (nunca 500).
        let (codigo, cuerpo) = get(puerto, "/api/status").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["running"], false);
        assert!(valor["elapsed"].is_number());
        assert!(valor["error"].is_null());

        // /api/results: sin escaneo previo, listo=false.
        let (codigo, cuerpo) = get(puerto, "/api/results").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["listo"], false);
        assert!(valor["resultado"].is_null());
    }

    /// Petición POST cruda (cuerpo JSON) por TcpStream; devuelve (código, cuerpo).
    async fn post(puerto: u16, ruta: &str, token: &str, cuerpo: &str) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", puerto))
            .await
            .unwrap();
        let peticion = format!(
            "POST {ruta} HTTP/1.1\r\nHost: 127.0.0.1:{puerto}\r\nContent-Type: application/json\r\nX-Session-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
            cuerpo.len()
        );
        socket.write_all(peticion.as_bytes()).await.unwrap();
        let mut respuesta = Vec::new();
        socket.read_to_end(&mut respuesta).await.unwrap();
        let texto = String::from_utf8_lossy(&respuesta).to_string();
        let (cabeceras, cuerpo) = texto.split_once("\r\n\r\n").unwrap_or((&texto, ""));
        let codigo: u16 = cabeceras
            .lines()
            .next()
            .and_then(|linea| linea.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cuerpo.to_string())
    }

    /// POST con cabeceras EXTRA (p. ej. `Origin: https://evil.example`) para
    /// probar los gates de CSRF de seguridad_post.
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
            .unwrap();
        let mut extra_str = String::new();
        for (k, v) in extra {
            extra_str.push_str(&format!("{k}: {v}\r\n"));
        }
        let peticion = format!(
            "POST {ruta} HTTP/1.1\r\nHost: 127.0.0.1:{puerto}\r\nContent-Type: application/json\r\nX-Session-Token: {token}\r\n{extra_str}Content-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
            cuerpo.len()
        );
        socket.write_all(peticion.as_bytes()).await.unwrap();
        let mut respuesta = Vec::new();
        socket.read_to_end(&mut respuesta).await.unwrap();
        let texto = String::from_utf8_lossy(&respuesta).to_string();
        let (cabeceras, cuerpo) = texto.split_once("\r\n\r\n").unwrap_or((&texto, ""));
        let codigo: u16 = cabeceras
            .lines()
            .next()
            .and_then(|linea| linea.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cuerpo.to_string())
    }

    /// POST con Content-Type arbitrario (para el gate de CSRF).
    async fn post_con_ctype(
        puerto: u16,
        ruta: &str,
        token: &str,
        ctype: &str,
        cuerpo: &str,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", puerto))
            .await
            .unwrap();
        let peticion = format!(
            "POST {ruta} HTTP/1.1\r\nHost: 127.0.0.1:{puerto}\r\nContent-Type: {ctype}\r\nX-Session-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
            cuerpo.len()
        );
        socket.write_all(peticion.as_bytes()).await.unwrap();
        let mut respuesta = Vec::new();
        socket.read_to_end(&mut respuesta).await.unwrap();
        let texto = String::from_utf8_lossy(&respuesta).to_string();
        let (cabeceras, cuerpo) = texto.split_once("\r\n\r\n").unwrap_or((&texto, ""));
        let codigo: u16 = cabeceras
            .lines()
            .next()
            .and_then(|linea| linea.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (codigo, cuerpo.to_string())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn smoke_test_post_seguridad() {
        const TOKEN: &str = "token-seguridad-456";
        let puerto = arrancar_servidor(TOKEN).await;

        // POST /api/scan sin token: 403 con codigo «token_invalido» (la causa
        // NO es de permisos: el frontend debe distinguirla de requiere_admin).
        let (codigo, cuerpo) =
            post(puerto, "/api/scan", "incorrecto", r#"{"modo":"discos"}"#).await;
        assert_eq!(codigo, 403, "POST sin token válido debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(
            valor["codigo"], "token_invalido",
            "el 403 por token debe llevar codigo=token_invalido"
        );

        // Origin externo (aunque el token sea válido): 403 origen_bloqueado.
        let (codigo, cuerpo) = post_con_cabeceras(
            puerto,
            "/api/scan",
            &[("Origin", "https://evil.example")],
            TOKEN,
            r#"{"modo":"discos"}"#,
        )
        .await;
        assert_eq!(codigo, 403, "Origin externo debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(
            valor["codigo"], "origen_bloqueado",
            "el 403 por Origin debe llevar codigo=origen_bloqueado"
        );

        // Content-Type incorrecto: 403 origen_bloqueado (también CSRF).
        let (codigo, cuerpo) = post_con_ctype(
            puerto,
            "/api/scan",
            TOKEN,
            "text/plain",
            r#"{"modo":"discos"}"#,
        )
        .await;
        assert_eq!(codigo, 403, "Content-Type no JSON debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(
            valor["codigo"], "origen_bloqueado",
            "el 403 por Content-Type debe llevar codigo=origen_bloqueado"
        );

        // POST /api/scan con token pero ruta de carpeta inexistente: 400.
        let (codigo, cuerpo) = post(
            puerto,
            "/api/scan",
            TOKEN,
            r#"{"modo":"carpeta","ruta":"Z:\no_existe"}"#,
        )
        .await;
        assert_eq!(codigo, 400, "ruta inexistente debe dar 400");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(valor["error"]
            .as_str()
            .unwrap_or("")
            .contains("No existe la ruta"));
    }

    /// v2.0.x (bug 1/7a): POST /api/ajustes/tweaks/toggle atraviesa los gates
    /// de seguridad con los headers correctos y RECHAZA sin tocar el Registro
    /// un id fuera del catálogo. Sin token → 403 token_invalido; con Origin
    /// externo → 403 origen_bloqueado; con headers válidos + id desconocido →
    /// 400 «Ajuste desconocido» (el gate ya pasó: el catálogo decide el 400,
    /// no los permisos — ningún tweak HKCU exige es_admin).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_tweaks_toggle_gates_y_catalogo() {
        const TOKEN: &str = "token-tweaks-789";
        let puerto = arrancar_servidor(TOKEN).await;

        // 1) Token incorrecto: 403 con codigo=token_invalido (nunca requiere_admin).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ajustes/tweaks/toggle",
            "malo",
            r#"{"id":"transparencia","activar":true}"#,
        )
        .await;
        assert_eq!(codigo, 403, "token inválido debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "token_invalido");

        // 2) Origin externo con token válido: 403 origen_bloqueado (CSRF).
        let (codigo, cuerpo) = post_con_cabeceras(
            puerto,
            "/api/ajustes/tweaks/toggle",
            &[("Origin", "https://evil.example")],
            TOKEN,
            r#"{"id":"transparencia","activar":true}"#,
        )
        .await;
        assert_eq!(codigo, 403, "Origin externo debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "origen_bloqueado");

        // 3) Headers válidos + id FUERA del catálogo: 400 lógico. El gate de
        //    seguridad ya pasó y el catálogo rechaza sin escribir en el
        //    Registro (ningún tweak se aplica, ni HKCU ni HKLM).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ajustes/tweaks/toggle",
            TOKEN,
            r#"{"id":"ajuste_inexistente_xyz","activar":true}"#,
        )
        .await;
        assert_eq!(codigo, 400, "id desconocido debe dar 400 (gate superado)");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(
            valor["error"]
                .as_str()
                .unwrap_or("")
                .contains("Ajuste desconocido"),
            "el 400 debe ser del catálogo: {:?}",
            valor["error"]
        );
        // Nunca debe confundirse con un problema de permisos.
        assert_ne!(valor["codigo"], "requiere_admin");
    }

    /// v2.3: GET /api/ajustes/perfiles devuelve el catálogo cerrado (3
    /// perfiles con sus tweaks, cuáles requieren admin y cuántos ya están
    /// activos) y POST /api/ajustes/perfiles/aplicar respeta los gates CSRF
    /// (403 token_invalido / origen_bloqueado) y rechaza con 400 un perfil
    /// inexistente (el gate ya pasó: el catálogo decide, no los permisos).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_perfiles_gates_y_catalogo() {
        const TOKEN: &str = "token-perfiles-303";
        let puerto = arrancar_servidor(TOKEN).await;

        // 1) GET perfiles: 200 con los 3 perfiles del catálogo.
        let (codigo, cuerpo) = get(puerto, "/api/ajustes/perfiles").await;
        assert_eq!(codigo, 200, "GET /api/ajustes/perfiles debe responder 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["ok"], true);
        assert_eq!(valor["reversible"], true);
        let perfiles = valor["perfiles"].as_array().expect("perfiles es array");
        assert_eq!(perfiles.len(), 3);
        let ids: Vec<&str> = perfiles
            .iter()
            .map(|p| p["id"].as_str().unwrap_or(""))
            .collect();
        assert!(
            ids.contains(&"gaming") && ids.contains(&"privacidad") && ids.contains(&"equilibrado")
        );
        // gaming incluye hags con requiere_admin=true; equilibrado es 100% HKCU.
        let gaming = perfiles.iter().find(|p| p["id"] == "gaming").unwrap();
        let hags = gaming["ajustes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "hags")
            .expect("gaming incluye hags");
        assert_eq!(hags["requiere_admin"], true);
        assert!(gaming["requieren_admin"].as_u64().unwrap_or(0) >= 1);
        let equilibrado = perfiles.iter().find(|p| p["id"] == "equilibrado").unwrap();
        assert_eq!(equilibrado["requieren_admin"], 0);
        for p in perfiles {
            assert!(p["ya_activos"].as_u64().is_some());
            assert!(p["nombre_i18n"]
                .as_str()
                .unwrap_or("")
                .starts_with("perfil_"));
        }

        // 2) POST aplicar sin token: 403 token_invalido.
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ajustes/perfiles/aplicar",
            "malo",
            r#"{"id":"gaming"}"#,
        )
        .await;
        assert_eq!(codigo, 403);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "token_invalido");

        // 3) POST aplicar con Origin externo: 403 origen_bloqueado (CSRF).
        let (codigo, cuerpo) = post_con_cabeceras(
            puerto,
            "/api/ajustes/perfiles/aplicar",
            &[("Origin", "https://evil.example")],
            TOKEN,
            r#"{"id":"gaming"}"#,
        )
        .await;
        assert_eq!(codigo, 403);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "origen_bloqueado");

        // 4) Perfil inexistente con headers válidos: 400 del catálogo.
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ajustes/perfiles/aplicar",
            TOKEN,
            r#"{"id":"perfil_fantasma"}"#,
        )
        .await;
        assert_eq!(
            codigo, 400,
            "perfil inexistente debe dar 400 (gate superado)"
        );
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(
            valor["error"]
                .as_str()
                .unwrap_or("")
                .contains("Perfil desconocido"),
            "el 400 debe citar el catálogo: {:?}",
            valor["error"]
        );
        assert_ne!(valor["codigo"], "requiere_admin");
    }

    /// v2.3: GET /api/config/exportar devuelve el JSON versionado completo
    /// (schema_version 1, app "dstforge", ui_prefs con las 7 claves, tweaks
    /// con los 11 ids del catálogo) y POST /api/config/importar respeta los
    /// gates CSRF (403 token_invalido / origen_bloqueado), rechaza con 400 un
    /// schema_version inválido y ids desconocidos, y acepta un import válido
    /// sin secciones (no-op sin tocar el Registro).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_config_exportar_importar() {
        const TOKEN: &str = "token-config-202";
        let puerto = arrancar_servidor(TOKEN).await;

        // 1) GET exportar: 200 con estructura versionada completa.
        let (codigo, cuerpo) = get(puerto, "/api/config/exportar").await;
        assert_eq!(codigo, 200, "GET /api/config/exportar debe responder 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["schema_version"], 1);
        assert_eq!(valor["app"], "dstforge");
        assert!(valor["exportado_en"].as_str().is_some());
        let prefs = valor["ui_prefs"].as_object().expect("ui_prefs es objeto");
        for clave in [
            "idioma",
            "posicion_pestanas",
            "transparencia",
            "modo_ui",
            "auto_escanear",
            "bienvenida_vista",
            "minimizar_a_bandeja",
        ] {
            assert!(prefs.contains_key(clave), "ui_prefs debe incluir {clave}");
        }
        let tweaks = valor["tweaks"].as_object().expect("tweaks es objeto");
        assert_eq!(
            tweaks.len(),
            11,
            "tweaks debe llevar los 11 ids del catálogo"
        );
        for id in [
            "telemetria_basica",
            "busqueda_web",
            "hags",
            "modo_juego",
            "desactivar_recall",
            "reducir_efectos_visuales",
        ] {
            assert!(
                tweaks.get(id).and_then(Value::as_bool).is_some(),
                "falta tweak {id}"
            );
        }

        // 2) POST importar sin token: 403 token_invalido (gate CSRF).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/config/importar",
            "malo",
            r#"{"schema_version":1}"#,
        )
        .await;
        assert_eq!(codigo, 403);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "token_invalido");

        // 3) POST importar con Origin externo: 403 origen_bloqueado (CSRF).
        let (codigo, cuerpo) = post_con_cabeceras(
            puerto,
            "/api/config/importar",
            &[("Origin", "https://evil.example")],
            TOKEN,
            r#"{"schema_version":1}"#,
        )
        .await;
        assert_eq!(codigo, 403);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "origen_bloqueado");

        // 4) schema_version inválido: 400 (gate ya superado).
        let (codigo, _) = post(
            puerto,
            "/api/config/importar",
            TOKEN,
            r#"{"schema_version":2}"#,
        )
        .await;
        assert_eq!(codigo, 400, "schema_version 2 debe dar 400");

        // 5) Id de tweak desconocido: 400.
        let (codigo, _) = post(
            puerto,
            "/api/config/importar",
            TOKEN,
            r#"{"schema_version":1,"tweaks":{"ajuste_fantasma":true}}"#,
        )
        .await;
        assert_eq!(codigo, 400, "id desconocido debe dar 400");

        // 6) Import válido SIN secciones: 200 ok=true y 0 tweaks aplicados
        //    (no-op: no toca el Registro ni el historial por defecto).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/config/importar",
            TOKEN,
            r#"{"schema_version":1}"#,
        )
        .await;
        assert_eq!(codigo, 200, "import mínimo válido debe dar 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["ok"], true);
        assert_eq!(valor["ui_prefs_aplicado"], false);
        assert_eq!(valor["tweaks_aplicados"], 0);
        assert_eq!(
            valor["tweaks_omitidos_admin"].as_array().map(|a| a.len()),
            Some(0)
        );
        assert_eq!(valor["historial_importado"], false);
    }

    /// MEN-08/IMP-01: el guard global de `Host` rechaza con 403
    /// `host_invalido` un GET sensible con `Host: evil.example` (DNS
    /// rebinding) y deja pasar `127.0.0.1:{puerto}` (200) y
    /// `localhost:{puerto}` (mayúsculas incluidas).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn guard_host_rechaza_rebinding() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        const TOKEN: &str = "token-host-202";
        let puerto = arrancar_servidor(TOKEN).await;

        /// GET crudo con `Host` arbitrario; devuelve (código, cuerpo).
        async fn get_con_host(puerto: u16, ruta: &str, host: &str) -> (u16, String) {
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", puerto))
                .await
                .unwrap_or_else(|e| panic!("conexión a 127.0.0.1:{puerto}: {e}"));
            socket
                .write_all(
                    format!("GET {ruta} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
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
                .and_then(|linea| linea.split_whitespace().nth(1))
                .and_then(|c| c.parse().ok())
                .unwrap_or(0);
            (codigo, cuerpo.to_string())
        }

        // 1) Host externo (rebinding): 403 con codigo host_no_permitido
        //    (v2.2 lote 7: código estructurado + params para i18n del frontend).
        let (codigo, cuerpo) = get_con_host(puerto, "/api/config/exportar", "evil.example").await;
        assert_eq!(codigo, 403, "Host evil.example debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["ok"], false);
        assert_eq!(valor["codigo"], "host_no_permitido");
        assert!(
            valor["error"].as_str().is_some(),
            "el 403 debe citar el error"
        );
        assert_eq!(valor["params"]["host"], "evil.example");

        // 2) Host sin puerto (mismo host pero otra entrada): también 403.
        let (codigo, _) = get_con_host(puerto, "/api/config/exportar", "evil.example:8080").await;
        assert_eq!(codigo, 403, "Host evil.example:8080 debe dar 403");

        // 3) Host canónico 127.0.0.1:{puerto}: 200.
        let (codigo, _) = get_con_host(
            puerto,
            "/api/config/exportar",
            &format!("127.0.0.1:{puerto}"),
        )
        .await;
        assert_eq!(codigo, 200, "Host 127.0.0.1:{puerto} debe dar 200");

        // 4) localhost:{puerto} en mayúsculas: 200 (case-insensitive).
        let (codigo, _) = get_con_host(
            puerto,
            "/api/config/exportar",
            &format!("LOCALHOST:{puerto}"),
        )
        .await;
        assert_eq!(codigo, 200, "Host LOCALHOST:{puerto} debe dar 200");

        // 5) Rutas fuera de /api/* siguen sin guard (no rompen /index.html).
        let (codigo, _) = get_con_host(puerto, "/index.html", "evil.example").await;
        assert_eq!(codigo, 200, "/index.html no pasa por el guard de Host");
    }

    /// v2.0.x (bug 1b/7a): GET /api/red/info expone el estado de administrador
    /// en DOS sitios: clave `admin` de primer nivel y `info.admin` (mismo
    /// valor), más el alias `es_admin`. El frontend lee `r.admin ?? r.info.admin`
    /// y ambos caminos deben coincidir con config::es_admin() (TokenElevation).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_red_info_admin_coherente() {
        const TOKEN: &str = "token-red-101";
        let puerto = arrancar_servidor(TOKEN).await;

        let (codigo, cuerpo) = get(puerto, "/api/red/info").await;
        assert_eq!(codigo, 200, "GET /api/red/info debe responder 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        let esperado = crate::config::es_admin();
        assert_eq!(
            valor["admin"].as_bool(),
            Some(esperado),
            "admin de primer nivel debe coincidir con config::es_admin()"
        );
        assert_eq!(
            valor["info"]["admin"].as_bool(),
            Some(esperado),
            "info.admin debe coincidir con config::es_admin()"
        );
        assert_eq!(
            valor["es_admin"].as_bool(),
            Some(esperado),
            "es_admin debe coincidir con config::es_admin()"
        );

        // /api/info (raíz): admin y es_admin siguen siendo el mismo valor.
        let (codigo, cuerpo) = get(puerto, "/api/info").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["admin"].as_bool(), Some(esperado));
        assert_eq!(valor["es_admin"].as_bool(), Some(esperado));
    }

    /// v2.0.x (bug 3): `POST /api/actualizaciones/abrir_url` rechaza con 400
    /// cualquier URL fuera de la whitelist estricta del catálogo de portales
    /// oficiales: dominios arbitrarios, dominios del catálogo con esquema NO
    /// HTTPS y URLs vacías. Sin token válido, 403 token_invalido (gate CSRF).
    /// La aceptación de URLs válidas se prueba con la función pura
    /// `actualizaciones::abrir_url_valida` (evita abrir el navegador del
    /// equipo desde una prueba).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn smoke_test_abrir_url_rechaza_dominios_arbitrarios() {
        const TOKEN: &str = "token-abrir-url-313";
        let puerto = arrancar_servidor(TOKEN).await;

        // Dominio arbitrario: 400 (nunca se intenta abrir).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/actualizaciones/abrir_url",
            TOKEN,
            r#"{"url":"https://evil.example/payload"}"#,
        )
        .await;
        assert_eq!(codigo, 400, "dominio arbitrario debe dar 400");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert!(
            valor["error"].as_str().unwrap_or("").contains("catálogo"),
            "el 400 debe citar el catálogo: {:?}",
            valor["error"]
        );

        // Dominio del catálogo pero esquema http:// (no HTTPS): 400.
        let (codigo, _) = post(
            puerto,
            "/api/actualizaciones/abrir_url",
            TOKEN,
            r#"{"url":"http://www.intel.com/content/www/us/en/download-center/home.html"}"#,
        )
        .await;
        assert_eq!(codigo, 400, "esquema no HTTPS debe dar 400");

        // Prefijo similar (typosquatting): 400.
        let (codigo, _) = post(
            puerto,
            "/api/actualizaciones/abrir_url",
            TOKEN,
            r#"{"url":"https://www.intel.com.ejil.com/x"}"#,
        )
        .await;
        assert_eq!(codigo, 400, "typosquatting debe dar 400");

        // URL vacía / cuerpo sin url: 400.
        let (codigo, _) = post(
            puerto,
            "/api/actualizaciones/abrir_url",
            TOKEN,
            r#"{"url":""}"#,
        )
        .await;
        assert_eq!(codigo, 400, "url vacía debe dar 400");
        let (codigo, _) = post(puerto, "/api/actualizaciones/abrir_url", TOKEN, "{}").await;
        assert_eq!(codigo, 400, "cuerpo sin url debe dar 400");

        // Sin token válido: 403 token_invalido (el gate va ANTES que la whitelist).
        let (codigo, _) = post(
            puerto,
            "/api/actualizaciones/abrir_url",
            "incorrecto",
            r#"{"url":"https://www.intel.com/content/www/us/en/download-center/home.html"}"#,
        )
        .await;
        assert_eq!(codigo, 403, "sin token válido debe dar 403");

        // Whitelist pura: las URLs del catálogo SÍ son aceptables y las
        // ajenas/no-HTTPS no (sin abrir nada).
        assert!(crate::actualizaciones::abrir_url_valida(
            "https://www.intel.com/content/www/us/en/download-center/home.html"
        ));
        assert!(!crate::actualizaciones::abrir_url_valida(
            "https://evil.example/x"
        ));
        assert!(!crate::actualizaciones::abrir_url_valida(
            "http://www.intel.com/content/www/us/en/download-center/home.html"
        ));
    }

    /// Integración de `/api/ui/preferencias`: GET 200 con las 7 claves
    /// snake_case, POST PARCIAL (solo sobrescribe las claves presentes),
    /// validación estricta → 400 y gate CSRF `seguridad_post` → 403
    /// `token_invalido`. El archivo REAL del usuario se preserva: se guarda su
    /// contenido original (bytes) al empezar y se restaura al terminar
    /// (éxito o pánico), para que la prueba no deje rastro en %LOCALAPPDATA%.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn smoke_test_ui_preferencias_get_post() {
        const TOKEN: &str = "token-ui-prefs-789";
        let puerto = arrancar_servidor(TOKEN).await;

        // Preserva el archivo real del usuario (si existe) para restaurarlo.
        // El guard `Drop` lo restaura TAMBIÉN si un assert paniquea: la prueba
        // no deja rastro en %LOCALAPPDATA% ni con fallos.
        struct RestaurarOriginal(std::path::PathBuf, Option<Vec<u8>>);
        impl Drop for RestaurarOriginal {
            fn drop(&mut self) {
                match self.1.take() {
                    Some(bytes) => {
                        let _ = std::fs::write(&self.0, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(&self.0);
                    }
                }
            }
        }
        let ruta = ui_prefs::ruta_ui_prefs();
        let _guardar = RestaurarOriginal(ruta.clone(), std::fs::read(&ruta).ok());
        // v2.5: SEMILLA determinista. El ui_prefs.json real del usuario puede
        // contener cualquier combinación de claves (tras una prueba manual ya
        // trae `minimizar_a_bandeja: true`), y las aserciones de «default» del
        // POST parcial dependerían de él. Se escribe un JSON HEREDADO conocido
        // (6 claves, sin `bienvenida_vista` ni `minimizar_a_bandeja`) antes de
        // medir: así la prueba es reproducible en cualquier máquina y además
        // cubre la ruta de archivo antiguo.
        std::fs::write(
            &ruta,
            r#"{"idioma":"es","posicion_pestanas":"arriba","transparencia":true,"modo_ui":"normal","auto_escanear":true}"#,
        )
        .expect("no se pudo sembrar el ui_prefs.json de la prueba");

        // POST completo con valores conocidos → 200 y eco con las 7 claves.
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ui/preferencias",
            TOKEN,
            r#"{"idioma":"en","posicion_pestanas":"izquierda","transparencia":false,"modo_ui":"avanzado","auto_escanear":false}"#,
        )
        .await;
        assert_eq!(codigo, 200, "POST completo debe dar 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["idioma"], "en");
        assert_eq!(valor["posicion_pestanas"], "izquierda");
        assert_eq!(valor["transparencia"], false);
        assert_eq!(valor["modo_ui"], "avanzado");
        assert_eq!(valor["auto_escanear"], false);
        // v2.5: la clave nueva arranca en false y el POST completo no la envía.
        assert_eq!(
            valor["minimizar_a_bandeja"], false,
            "minimizar_a_bandeja ausente → default false"
        );

        // v2.5: activar la bandeja (cambio en vivo) y comprobar el eco.
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ui/preferencias",
            TOKEN,
            r#"{"minimizar_a_bandeja":true}"#,
        )
        .await;
        assert_eq!(codigo, 200, "POST de minimizar_a_bandeja debe dar 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["minimizar_a_bandeja"], true);
        assert_eq!(
            valor["idioma"], "en",
            "el resto de claves se conserva en el POST parcial"
        );

        // POST PARCIAL `{"modo_ui":"normal","auto_escanear":true}`: solo esas
        // dos claves cambian; el resto se conserva (persistencia real).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ui/preferencias",
            TOKEN,
            r#"{"modo_ui":"normal","auto_escanear":true}"#,
        )
        .await;
        assert_eq!(codigo, 200, "POST parcial debe dar 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["idioma"], "en", "idioma ausente → se conserva");
        assert_eq!(
            valor["posicion_pestanas"], "izquierda",
            "posicion_pestanas ausente → se conserva"
        );
        assert_eq!(
            valor["transparencia"], false,
            "transparencia ausente → se conserva"
        );
        assert_eq!(
            valor["modo_ui"], "normal",
            "modo_ui presente → se actualiza"
        );
        assert_eq!(
            valor["auto_escanear"], true,
            "auto_escanear presente → se actualiza"
        );
        assert_eq!(
            valor["minimizar_a_bandeja"], true,
            "minimizar_a_bandeja ausente → se conserva (v2.5)"
        );

        // GET refleja el estado persistido en disco (7 claves: las 5 históricas
        // + `bienvenida_vista` (v2.1) + `minimizar_a_bandeja` (v2.5)).
        let (codigo, cuerpo) = get(puerto, "/api/ui/preferencias").await;
        assert_eq!(codigo, 200, "GET debe dar 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        let obj = valor.as_object().unwrap();
        assert_eq!(obj.len(), 7, "el GET devuelve exactamente las 7 claves");
        assert_eq!(valor["idioma"], "en");
        assert_eq!(valor["modo_ui"], "normal");
        assert_eq!(valor["auto_escanear"], true);
        assert_eq!(valor["minimizar_a_bandeja"], true);

        // Validación estricta → 400 sin mutar el estado.
        let (codigo, _) = post(puerto, "/api/ui/preferencias", TOKEN, r#"{"idioma":"fr"}"#).await;
        assert_eq!(codigo, 400, "idioma fuera de {{es,en}} debe dar 400");
        let (codigo, _) = post(
            puerto,
            "/api/ui/preferencias",
            TOKEN,
            r#"{"auto_escanear":1}"#,
        )
        .await;
        assert_eq!(codigo, 400, "bool no estricto debe dar 400");
        let (codigo, _) = post(
            puerto,
            "/api/ui/preferencias",
            TOKEN,
            r#"{"minimizar_a_bandeja":"sí"}"#,
        )
        .await;
        assert_eq!(
            codigo, 400,
            "minimizar_a_bandeja no bool debe dar 400 (v2.5)"
        );
        let (codigo, _) = post(puerto, "/api/ui/preferencias", TOKEN, r#""hola""#).await;
        assert_eq!(codigo, 400, "cuerpo no-objeto debe dar 400");
        let (codigo, _) = post(
            puerto,
            "/api/ui/preferencias",
            TOKEN,
            r#"{"modo_ui":"expert"}"#,
        )
        .await;
        assert_eq!(
            codigo, 400,
            "modo_ui fuera de {{normal,avanzado}} debe dar 400"
        );
        // El estado NO mutó tras los rechazos.
        let (codigo, cuerpo) = get(puerto, "/api/ui/preferencias").await;
        assert_eq!(codigo, 200);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["idioma"], "en");
        assert_eq!(valor["modo_ui"], "normal");

        // Gate CSRF (seguridad_post): sin token válido → 403 token_invalido.
        let (codigo, cuerpo) = post(
            puerto,
            "/api/ui/preferencias",
            "incorrecto",
            r#"{"idioma":"es"}"#,
        )
        .await;
        assert_eq!(codigo, 403, "POST sin token válido debe dar 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "token_invalido");
        // (El archivo original del usuario se restaura al salir vía el guard.)
    }

    /// v2.5: las dos rutas de comprobación de versiones existen y pasan por el
    /// gate CSRF (403 `token_invalido` con token malo / `origen_bloqueado` con
    /// Origin ajeno), y `POST /api/app/abrir_release` rechaza con 400 toda URL
    /// fuera de `https://github.com/megatrondst/DSTForge/…` SIN abrir nada.
    /// No se prueba el camino con red (evita depender de Internet en el test).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_comprobar_actualizacion_gated() {
        const TOKEN: &str = "token-versiones-601";
        let puerto = arrancar_servidor(TOKEN).await;

        // Gate CSRF: sin token válido → 403 token_invalido (la ruta existe).
        let (codigo, cuerpo) = post(
            puerto,
            "/api/app/comprobar_actualizacion",
            "incorrecto",
            "{}",
        )
        .await;
        assert_eq!(codigo, 403, "comprobar_actualizacion sin token → 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "token_invalido");

        // Origin ajeno con token válido → 403 origen_bloqueado.
        let (codigo, cuerpo) = post_con_cabeceras(
            puerto,
            "/api/app/comprobar_actualizacion",
            &[("Origin", "https://evil.example")],
            TOKEN,
            "{}",
        )
        .await;
        assert_eq!(codigo, 403);
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "origen_bloqueado");

        // abrir_release: gate CSRF también.
        let (codigo, _) = post(puerto, "/api/app/abrir_release", "malo", r#"{"url":""}"#).await;
        assert_eq!(codigo, 403, "abrir_release sin token → 403");

        // abrir_release con URL ajena: 400 y NADA abierto.
        for url in [
            r#"{"url":"https://github.com.ejil.com/megatrondst/DSTForge/releases/tag/v2.1.0"}"#,
            r#"{"url":"http://github.com/megatrondst/DSTForge/releases/tag/v2.1.0"}"#,
            r#"{"url":"https://github.com/megatrondst/Otro/releases/tag/v1"}"#,
            r#"{"url":"https://github.com/megatrondst/DSTForge"}"#,
            r#"{}"#,
        ] {
            let (codigo, _) = post(puerto, "/api/app/abrir_release", TOKEN, url).await;
            assert_eq!(codigo, 400, "URL ajena debe dar 400: {url}");
        }

        // aplicar_actualizacion: gate CSRF (403 sin token) y 400 con token si
        // no hay ninguna actualización verificada previamente (sin red).
        let (codigo, cuerpo) = post(puerto, "/api/app/aplicar_actualizacion", "malo", "{}").await;
        assert_eq!(codigo, 403, "aplicar_actualizacion sin token → 403");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "token_invalido");

        let (codigo, _) = post(puerto, "/api/app/aplicar_actualizacion", TOKEN, "{}").await;
        assert_eq!(
            codigo, 400,
            "aplicar_actualizacion sin candidato verificado → 400"
        );

        // La allowlist pura coincide con la del backend de validación.
        assert!(versiones::url_release_valida(
            "https://github.com/megatrondst/DSTForge/releases/tag/v2.1.0"
        ));
        assert!(!versiones::url_release_valida(
            "https://github.com/megatrondst/DSTForge/"
        ));
    }

    /// v2.0.x (cobertura crítica): TODAS las rutas POST destructivas pasan por
    /// el gate CSRF `seguridad_post` ANTES de cualquier efecto sobre el disco
    /// o el sistema. Con `X-Session-Token` inválido/vacío responden 403 con
    /// `codigo == "token_invalido"`; con `Origin: https://evil.example`
    /// (aunque el token sea válido) responden 403 con
    /// `codigo == "origen_bloqueado"`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rutas_post_destructivas_gated_csrf() {
        const TOKEN: &str = "token-destructivas-500";
        let puerto = arrancar_servidor(TOKEN).await;

        // Rutas destructivas críticas + cuerpos que NUNCA deberían ejecutarse
        // (el gate debe responder antes de que el handler toque nada).
        let rutas = [
            ("/api/clean", r#"{"scan_id":"no-existe","indices":[0]}"#),
            (
                "/api/limpieza/papelera_archivo",
                r#"{"rutas":["C:\\Windows\\System32"]}"#,
            ),
            ("/api/datos/deshacer_todo", "{}"),
            (
                "/api/ajustes/tweaks/toggle",
                r#"{"id":"transparencia","activar":true}"#,
            ),
            ("/api/sistema/procesos/terminar", r#"{"pids":[4]}"#),
        ];

        for (ruta, cuerpo) in rutas {
            // 1) Token incorrecto: 403 token_invalido.
            let (codigo, cuerpo_resp) = post(puerto, ruta, "token-incorrecto", cuerpo).await;
            assert_eq!(codigo, 403, "POST {ruta} con token inválido debe dar 403");
            let valor: Value = serde_json::from_str(&cuerpo_resp)
                .unwrap_or_else(|e| panic!("cuerpo JSON de {ruta}: {e}: {cuerpo_resp}"));
            assert_eq!(
                valor["codigo"], "token_invalido",
                "POST {ruta} con token inválido debe llevar codigo=token_invalido"
            );

            // 2) Token vacío (cabecera presente pero vacía): mismo rechazo.
            let (codigo, cuerpo_resp) = post(puerto, ruta, "", cuerpo).await;
            assert_eq!(codigo, 403, "POST {ruta} sin token debe dar 403");
            let valor: Value = serde_json::from_str(&cuerpo_resp).unwrap();
            assert_eq!(
                valor["codigo"], "token_invalido",
                "POST {ruta} sin token debe llevar codigo=token_invalido"
            );

            // 3) Origin externo con token válido: 403 origen_bloqueado (CSRF).
            let (codigo, cuerpo_resp) = post_con_cabeceras(
                puerto,
                ruta,
                &[("Origin", "https://evil.example")],
                TOKEN,
                cuerpo,
            )
            .await;
            assert_eq!(codigo, 403, "POST {ruta} con Origin externo debe dar 403");
            let valor: Value = serde_json::from_str(&cuerpo_resp)
                .unwrap_or_else(|e| panic!("cuerpo JSON de {ruta}: {e}: {cuerpo_resp}"));
            assert_eq!(
                valor["codigo"], "origen_bloqueado",
                "POST {ruta} con Origin externo debe llevar codigo=origen_bloqueado"
            );
        }
    }

    // -------------------------------------------------------------------------
    // v2.2 lote 6a: paridad y forma de los diccionarios I18N embebidos.
    // -------------------------------------------------------------------------

    use serde::Deserialize as _;

    /// Parsea un JSON `{String: String}` plano conservando TODAS las claves:
    /// un `serde_json::Value` o un `HashMap` silenciarían claves duplicadas,
    /// así que se usa un `Visitor` propio que acumula cada entrada del mapa.
    struct DiccionarioPlano(Vec<(String, String)>);

    impl<'de> serde::Deserialize<'de> for DiccionarioPlano {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            struct Visitante;
            impl<'de> serde::de::Visitor<'de> for Visitante {
                type Value = DiccionarioPlano;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("objeto plano de claves String con valores String")
                }
                fn visit_map<A>(self, mut mapa: A) -> Result<Self::Value, A::Error>
                where
                    A: serde::de::MapAccess<'de>,
                {
                    let mut entradas = Vec::new();
                    while let Some(par) = mapa.next_entry::<String, String>()? {
                        entradas.push(par);
                    }
                    Ok(DiccionarioPlano(entradas))
                }
            }
            deserializer.deserialize_map(Visitante)
        }
    }

    /// Códigos `be_*` del backend (v2.2 lote 7) que DEBEN existir en los dos
    /// diccionarios: cada `codigo` estructurado que emite Rust tiene traducción
    /// ES y EN con los mismos placeholders.
    const CODIGOS_BE: [&str; 24] = [
        "be_host_no_permitido",
        "be_instantanea_error_guardar",
        "be_recurso_no_encontrado",
        "be_json_invalido",
        "be_prefs_error_guardar",
        "be_escaneo_en_curso",
        "be_ruta_no_encontrada",
        "be_plan_guid_invalido",
        "be_valor_binario_invalido",
        "be_ajuste_desconocido",
        "be_perfil_desconocido",
        "be_explorer_reiniciado",
        "be_explorer_no_relanzado",
        "be_audio_requiere_admin",
        "be_audio_reinicio_fallido",
        "be_accion_desconocida",
        "be_accion_fallida",
        "be_cola_cancelacion_solicitada",
        "be_descarga_hilo_fallido",
        "be_amdnr_no_instalado",
        "be_requiere_admin",
        "be_token_invalido",
        "be_origen_bloqueado",
        "be_uac_cancelado",
    ];

    /// Valida un diccionario: forma plano String->String, 0 duplicados y
    /// exactamente 1102 claves (1047 del lote 6a + 22 códigos `be_*` del
    /// lote 7 + 17 del lote 8 + 7 del lote 9 + 9 del lote 10: `firma_th`,
    /// `firma_valida`, `firma_sin_firma`, `firma_invalida`,
    /// `firma_no_verificable` y sus 4 tooltips `*_tip`; ninguna perdida en
    /// ninguna extracción).
    fn validar_diccionario(ruta: &str, json: &str) -> std::collections::HashSet<String> {
        let dic = DiccionarioPlano::deserialize(&mut serde_json::Deserializer::from_str(json))
            .unwrap_or_else(|e| panic!("{ruta}: JSON inválido o no plano String->String: {e}"));
        let mut vistos = std::collections::HashSet::new();
        let mut duplicadas: Vec<&str> = Vec::new();
        for (clave, _) in &dic.0 {
            if !vistos.insert(clave.as_str()) {
                duplicadas.push(clave);
            }
        }
        assert!(
            duplicadas.is_empty(),
            "{ruta} tiene claves duplicadas: {duplicadas:?}"
        );
        assert_eq!(
            dic.0.len(),
            1112,
            "{ruta} debe tener 1112 claves (tiene {})",
            dic.0.len()
        );
        vistos.into_iter().map(str::to_string).collect()
    }

    #[test]
    fn i18n_es_y_en_son_planos_paritos_y_completos() {
        let es = validar_diccionario("es.json", I18N_ES_JSON);
        let en = validar_diccionario("en.json", I18N_EN_JSON);
        let solo_es: Vec<&String> = es.difference(&en).collect();
        let solo_en: Vec<&String> = en.difference(&es).collect();
        assert!(
            solo_es.is_empty() && solo_en.is_empty(),
            "paridad ES/EN rota — solo en ES: {solo_es:?}; solo en EN: {solo_en:?}"
        );
        // v2.2 lote 7: TODOS los códigos `be_*` del backend existen en los dos
        // diccionarios (garantía explícita, además de la paridad bidireccional).
        for clave in CODIGOS_BE {
            assert!(es.contains(clave), "es.json debe definir la clave {clave}");
            assert!(en.contains(clave), "en.json debe definir la clave {clave}");
        }
    }

    /// v2.2 lote 8: instantáneas «Antes / Después» — GET responde 200 con
    /// `{ok: true, instantaneas: [], comparativa: null}` (archivo propio
    /// ausente en el test) y ambos POST pasan por el gate CSRF
    /// `seguridad_post` (403 `token_invalido` sin token).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn instantaneas_rutas_y_gate_csrf() {
        const TOKEN: &str = "token-instantaneas-608";
        let puerto = arrancar_servidor(TOKEN).await;

        let (codigo, cuerpo) = get(puerto, "/api/instantaneas").await;
        assert_eq!(codigo, 200, "GET /api/instantaneas debe responder 200");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["ok"], true, "GET /api/instantaneas debe dar ok: true");
        assert!(
            valor["instantaneas"].is_array(),
            "GET /api/instantaneas debe devolver un array instantaneas"
        );
        // El directorio de datos es el real del usuario (o DSTFORGE_DATA_DIR):
        // con < 2 instantáneas la comparativa es null; con >= 2 es un objeto.
        assert!(
            valor["comparativa"].is_null() || valor["comparativa"].is_object(),
            "comparativa debe ser null o un objeto de comparativa"
        );

        for ruta in ["/api/instantaneas", "/api/instantaneas/limpiar"] {
            let (codigo, cuerpo) = post(puerto, ruta, "", "{}").await;
            assert_eq!(codigo, 403, "POST {ruta} sin token debe dar 403");
            let valor: Value = serde_json::from_str(&cuerpo).unwrap();
            assert_eq!(valor["codigo"], "token_invalido");
        }
    }

    #[test]
    fn index_html_carga_i18n_js_antes_de_app_js() {
        let i18n = INDEX_HTML
            .find("<script src=\"/static/i18n.js\"></script>")
            .expect("index.html debe cargar /static/i18n.js");
        let app = INDEX_HTML
            .find("<script src=\"/static/app.js\"></script>")
            .expect("index.html debe cargar /static/app.js");
        assert!(
            i18n < app,
            "/static/i18n.js debe cargar ANTES de /static/app.js (sin carreras)"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn modulos_js_sirven_allowlist_y_orden_en_index_html() {
        let modulos = [
            "core.js",
            "resumen.js",
            "red.js",
            "sistema.js",
            "actualizaciones.js",
            "ajustes.js",
        ];

        // 1) Orden de carga en index.html: i18n.js < 6 módulos en orden < app.js.
        let mut anterior = INDEX_HTML
            .find("<script src=\"/static/i18n.js\"></script>")
            .expect("index.html debe cargar /static/i18n.js");
        for m in modulos {
            let etiqueta = format!("<script src=\"/static/js/{m}\"></script>");
            let pos = INDEX_HTML
                .find(&etiqueta)
                .unwrap_or_else(|| panic!("index.html debe cargar {etiqueta}"));
            assert!(
                anterior < pos,
                "{etiqueta} debe aparecer en orden tras el script anterior"
            );
            anterior = pos;
        }
        let pos_app = INDEX_HTML
            .find("<script src=\"/static/app.js\"></script>")
            .expect("index.html debe cargar /static/app.js");
        assert!(
            anterior < pos_app,
            "los módulos /static/js/*.js deben cargar antes de /static/app.js"
        );

        // 2) Cada módulo de la allowlist responde 200, Content-Type JS y no vacío.
        let puerto = arrancar_servidor("token-modulos-js").await;
        for m in modulos {
            let ruta = format!("/static/js/{m}");
            let (codigo_cab, cabeceras) = get_cabeceras(puerto, &ruta).await;
            assert_eq!(codigo_cab, 200, "GET {ruta} debe responder 200");
            let cab_min = cabeceras.to_ascii_lowercase();
            assert!(
                cab_min.contains("content-type: application/javascript"),
                "GET {ruta} debe devolver Content-Type JS, recibido: {cabeceras}"
            );
            let (codigo, cuerpo) = get(puerto, &ruta).await;
            assert_eq!(codigo, 200, "GET {ruta} debe responder 200");
            assert!(!cuerpo.is_empty(), "{ruta} no puede estar vacío");
        }

        // 3) Módulo inexistente → 404 estructurado `recurso_no_encontrado`.
        let (codigo, cuerpo) = get(puerto, "/static/js/inexistente.js").await;
        assert_eq!(codigo, 404, "/static/js/inexistente.js debe dar 404");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(
            valor["codigo"], "recurso_no_encontrado",
            "el 404 debe devolver codigo == recurso_no_encontrado"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn i18n_js_sirve_diccionarios_completos() {
        let puerto = arrancar_servidor("token-i18n").await;
        let (codigo, cuerpo) = get(puerto, "/static/i18n.js").await;
        assert_eq!(codigo, 200, "GET /static/i18n.js debe responder 200");
        assert!(
            cuerpo.contains("window.I18N="),
            "/static/i18n.js debe definir window.I18N"
        );
        assert!(cuerpo.contains("\"es\":{") && cuerpo.contains("\"en\":{"));
        for clave in ["modo_normal", "perfil_err"] {
            assert!(
                cuerpo.contains(clave),
                "/static/i18n.js debe incluir {clave}"
            );
        }
        // Paridad real servida: extraer el objeto y validar ambos idiomas.
        let inicio = cuerpo.find("window.I18N=").unwrap() + "window.I18N=".len();
        let objeto: serde_json::Value =
            serde_json::from_str(cuerpo[inicio..].trim_end_matches(';'))
                .expect("/static/i18n.js debe servir JSON válido tras window.I18N=");
        assert_eq!(objeto["es"].as_object().map(|o| o.len()), Some(1112));
        assert_eq!(objeto["en"].as_object().map(|o| o.len()), Some(1112));
    }

    /// v2.2 lote 7: errores estructurados — un POST con JSON roto y una ruta
    /// inexistente devuelven `codigo` máquina-legible (además del `error` en
    /// español, que sigue siendo el fallback retrocompatible).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn errores_http_llevan_codigo_estructurado() {
        const TOKEN: &str = "token-codigos-789";
        let puerto = arrancar_servidor(TOKEN).await;

        // 1) POST /api/ui/preferencias con JSON roto → 400 `json_invalido`.
        let (codigo, cuerpo) = post(puerto, "/api/ui/preferencias", TOKEN, "{cuerpo_roto").await;
        assert_eq!(codigo, 400, "JSON roto debe dar 400");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "json_invalido");
        assert!(
            valor["error"].as_str().is_some(),
            "el 400 debe conservar «error»"
        );

        // 2) Ruta inexistente → 404 `ruta_no_encontrada` con params.
        let (codigo, cuerpo) = get(puerto, "/api/no_existe_en_este_lote7").await;
        assert_eq!(codigo, 404, "ruta inexistente debe dar 404");
        let valor: Value = serde_json::from_str(&cuerpo).unwrap();
        assert_eq!(valor["codigo"], "ruta_no_encontrada");
        assert!(
            valor["error"].as_str().is_some(),
            "el 404 debe conservar «error»"
        );
        assert_eq!(
            valor["params"]["ruta"], "/api/no_existe_en_este_lote7",
            "el 404 debe citar la ruta en params"
        );
    }
}

#[cfg(test)]
mod pruebas_log_cola {
    use super::*;

    /// v2.1.1 IMP-10: el visor lee la cola del log, no el archivo completo, y
    /// descarta la primera línea truncada por el seek.
    #[test]
    fn leer_ultimas_lineas_devuelve_cola_sin_linea_truncada() {
        let dir = std::env::temp_dir().join("dstforge_server_log_cola");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("dstforge_log.txt");

        // 300 líneas numeradas, cada una con relleno para superar 256 KB.
        let mut texto = String::new();
        for i in 0..300 {
            texto.push_str(&format!("linea-{i:03} {}\n", "x".repeat(1000)));
        }
        std::fs::write(&ruta, texto.as_bytes()).unwrap();
        assert!(std::fs::metadata(&ruta).unwrap().len() > LOG_TAIL_MIN);

        let lineas = leer_ultimas_lineas(&ruta, LOG_LINEAS).unwrap();
        assert_eq!(lineas.len(), LOG_LINEAS, "deben devolverse 200 líneas");
        assert!(
            lineas
                .first()
                .map(|s| s.starts_with("linea-100"))
                .unwrap_or(false),
            "la cola debe empezar en la línea 100"
        );
        assert!(
            lineas
                .last()
                .map(|s| s.starts_with("linea-299"))
                .unwrap_or(false),
            "la cola debe terminar en la línea 299"
        );
        for (n, linea) in lineas.iter().enumerate() {
            let esperado = format!("linea-{}", 100 + n);
            assert!(linea.starts_with(&esperado), "{n}: {linea} != {esperado}");
        }

        // Log menor que la ventana: se devuelve completo (sin línea fantasma).
        let corto = dir.join("corto.txt");
        std::fs::write(&corto, b"a\nb\nc\n").unwrap();
        let lineas = leer_ultimas_lineas(&corto, LOG_LINEAS).unwrap();
        assert_eq!(
            lineas,
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );

        // Líneas exactamente 200 con seek parcial: sin truncación visible.
        let exacto = dir.join("exacto.txt");
        let mut texto = String::new();
        for i in 0..200 {
            texto.push_str(&format!("e-{i:03} {}\n", "y".repeat(2000)));
        }
        std::fs::write(&exacto, texto.as_bytes()).unwrap();
        let lineas = leer_ultimas_lineas(&exacto, LOG_LINEAS).unwrap();
        assert_eq!(lineas.len(), LOG_LINEAS);
        assert!(
            lineas
                .first()
                .map(|s| s.starts_with("e-000"))
                .unwrap_or(false),
            "con la ventana ampliada deben llegar las 200 líneas completas"
        );

        // Archivo vacío y archivo inexistente: sin líneas y error respectivo.
        let vacio = dir.join("vacio.txt");
        std::fs::write(&vacio, b"").unwrap();
        assert!(leer_ultimas_lineas(&vacio, LOG_LINEAS).unwrap().is_empty());
        assert!(leer_ultimas_lineas(&dir.join("no_existe.txt"), LOG_LINEAS).is_err());

        // Multibyte cortado por la ventana: decodificación lossy, sin panic.
        let utf = dir.join("utf.txt");
        let mut texto = String::new();
        for i in 0..300 {
            texto.push_str(&format!("ñandú-{i:03} {}\n", "z".repeat(1000)));
        }
        std::fs::write(&utf, texto.as_bytes()).unwrap();
        let lineas = leer_ultimas_lineas(&utf, LOG_LINEAS).unwrap();
        assert_eq!(lineas.len(), LOG_LINEAS);
        assert!(lineas.last().unwrap().starts_with("ñandú-299"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
