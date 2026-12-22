#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! DSTForge v2.0.0 — punto de entrada nativo (Tauri v2).
//!
//! Arranca el micro-servidor axum en `127.0.0.1:0` (puerto efímero), fuerza el
//! tema oscuro DWM y aplica el efecto Acrylic azul oscuro vía
//! `SetWindowCompositionAttribute` de `user32.dll` (FFI directo), restaura el
//! tamaño/posición/maximizado de la sesión anterior y apunta la ventana a
//! `http://127.0.0.1:{puerto}`.
//!
//! El FFI es deliberadamente directo (no `window.set_effects`): Tauri v2.13
//! puede sobrescribir los atributos DWM con su propio pipeline de vibración, y
//! aquí se necesita control exacto del orden y del HRESULT de cada llamada
//! (se imprimen en consola con prefijo `[dstforge]` para diagnóstico).
//!
//! El frontend (index.html + app.js + style.css) vive embebido en el binario
//! vía `include_str!`/`include_bytes!` en `server.rs`: ejecutable 100%
//! autocontenido, sin frontendDist ni archivos externos.
//!
//! El atributo de la línea 1
//! (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`) fija
//! el subsistema PE en WINDOWS_GUI en builds `--release`: NUNCA se abre ventana
//! de consola negra, ni en el arranque normal ni al elevar a Modo administrador.

// Los 19 módulos se declaran AQUÍ, en un único sitio (v2.2 I9): antes seis
// vivían como `#[path] pub mod` dentro de server.rs, lo que dificultaba
// rastrear la estructura del crate. Ahora todos son módulos de nivel de
// crate y server.rs los alcanza vía `crate::…`.
mod actualizaciones;
mod ajustes;
mod almacenamiento;
mod api_common;
mod api_limpieza;
mod config;
mod diagnostico;
mod instantaneas;
mod nvme_smart;
mod procesos;
mod red;
mod reportes;
mod scan;
mod server;
mod sistema;
mod tareas;
mod ui_prefs;
mod versiones;
mod win_http;
mod win_net;
mod win_reg;
mod win_scm;
mod winsat;

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewWindow, WindowEvent};

/// HWND de la ventana principal (crudo, `isize`), compartido con `server.rs`:
/// `setup()` lo guarda al crear la ventana y `POST /api/ui/preferencias` lo
/// lee para aplicar/quitar el efecto Acrylic nativo EN VIVO cuando cambia la
/// preferencia `transparencia` (0 = ventana todavía no creada).
pub static HWND_PRINCIPAL: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);

/// Handle global de la app Tauri (lo guarda `setup()`): permite enrutar
/// trabajo al hilo principal de la ventana. `SetWindowCompositionAttribute`
/// solo es seguro desde el hilo DUEÑO del HWND: desde un hilo sin bucle de
/// mensajes (p. ej. un worker tokio del servidor HTTP) se queda bloqueado
/// esperando la cola de la ventana, así que la conmutación EN VIVO del
/// Acrylic viaja por `en_hilo_principal` y el handler responde al instante.
pub static APP_HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// Encola `f` en el hilo principal (bucle de eventos de la ventana). Si la
/// app aún no está lista, se ignora silenciosamente (no-op defensivo, igual
/// que HWND 0 en `aplicar_acrylic_dwm`).
pub fn en_hilo_principal(f: impl FnOnce() + Send + 'static) {
    if let Some(h) = APP_HANDLE.get() {
        let _ = h.run_on_main_thread(f);
    }
}

// ---------------------------------------------------------------------------
// v2.5: bandeja del sistema (System Tray) opcional
// ---------------------------------------------------------------------------

/// Icono de bandeja vivo (una sola instancia). `None` = la bandeja está
/// apagada (preferencia `minimizar_a_bandeja == false`, el valor por defecto).
/// Se crea/oculta en vivo desde `POST /api/ui/preferencias` vía
/// [`sincronizar_bandeja`]. `TrayIconInner` es `Send + Sync` (unsafe impl en
/// tauri 2.13: siempre se toca desde el hilo principal), así que puede vivir
/// en un `static`.
pub static BANDEJA: Mutex<Option<tauri::tray::TrayIcon<tauri::Wry>>> = Mutex::new(None);

/// `true` cuando el usuario pulsó **«Salir»** en el menú de la bandeja: el
/// `CloseRequested` debe terminar el proceso aunque `minimizar_a_bandeja` esté
/// activo (si no, la ventana se ocultaría y la app nunca moriría).
pub static SALIR_PEDIDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Etiquetas del menú contextual de la bandeja según el idioma guardado en
/// disco. (ES por defecto; EN solo si la preferencia lo pide.) Delega en
/// [`textos_bandeja_para`]: la ruta en vivo ya fija el idioma explícitamente
/// (lote 7), así que esta sobra queda como API de conveniencia.
#[allow(dead_code)]
fn textos_bandeja() -> (&'static str, &'static str, &'static str) {
    textos_bandeja_para(ui_prefs::cargar().idioma)
}

/// Etiquetas del menú contextual de la bandeja para un idioma DADO
/// (`pub(crate)` para el test unitario del lote 7):
/// `(tooltip, «Abrir/Open», «Salir/Exit»)`.
pub(crate) fn textos_bandeja_para(
    idioma: ui_prefs::Idioma,
) -> (&'static str, &'static str, &'static str) {
    match idioma {
        ui_prefs::Idioma::En => ("DSTForge", "Open DSTForge", "Exit"),
        ui_prefs::Idioma::Es => ("DSTForge", "Abrir DSTForge", "Salir"),
    }
}

/// Construye el menú contextual de la bandeja (Abrir / Salir) en el idioma
/// dado. Lo usan tanto [`crear_bandeja`] (creación inicial) como
/// [`sincronizar_bandeja`] (reemplazo EN VIVO del menú al cambiar `idioma`,
/// sin destruir el `TrayIcon`: no parpadea el icono).
pub(crate) fn construir_menu_bandeja(
    app: &tauri::AppHandle<tauri::Wry>,
    idioma: ui_prefs::Idioma,
) -> Result<tauri::menu::Menu<tauri::Wry>, tauri::Error> {
    let (_tooltip, abrir, salir) = textos_bandeja_para(idioma);
    let item_abrir = tauri::menu::MenuItem::with_id(app, "abrir", abrir, true, None::<&str>)?;
    let item_salir = tauri::menu::MenuItem::with_id(app, "salir", salir, true, None::<&str>)?;
    tauri::menu::Menu::with_items(app, &[&item_abrir, &item_salir])
}

/// Muestra y enfoca la ventana principal (clic izquierdo en la bandeja o
/// «Abrir DSTForge» del menú). Si no existe la app, es un no-op.
pub fn mostrar_ventana() {
    let Some(app) = APP_HANDLE.get().cloned() else {
        return;
    };
    if let Some(ventana) = app.get_webview_window("main") {
        let _ = ventana.show();
        let _ = ventana.unminimize();
        let _ = ventana.set_focus();
    }
}

/// Crea el icono de bandeja con su menú mínimo (Abrir / Salir). El icono se
/// reutiliza del recurso de aplicación embebido (`icons/dstforge.ico`, que
/// `tauri-build` incrusta como icono del exe), así que NO se añade la crate
/// `image` al build. Si el recurso no estuviera disponible se crea igualmente,
/// sin icono personalizado (el sistema pone el genérico) y se registra el
/// motivo en stderr con el prefijo `[dstforge]`. El menú se construye en el
/// idioma dado (v2.2 lote 7: al cambiar `idioma` se reemplaza EN VIVO sin
/// recrear el icono — ver [`sincronizar_bandeja`]).
pub fn crear_bandeja(app: &tauri::AppHandle<tauri::Wry>, idioma: ui_prefs::Idioma) {
    let mut builder = tauri::tray::TrayIconBuilder::with_id("dstforge-bandeja")
        .tooltip(format!("DSTForge v{}", config::APP_VERSION))
        // El clic izquierdo NO abre el menú: muestra la ventana (ver el
        // `on_tray_icon_event` de abajo). El menú sale con el clic derecho.
        .show_menu_on_left_click(false)
        .show_menu_on_right_click(true);

    match tauri::image::Image::from_app_icon_resource(32) {
        Ok(icono) => {
            builder = builder.icon(icono);
        }
        Err(e) => eprintln!("[dstforge] bandeja sin icono propio: {e}"),
    }

    let menu = match construir_menu_bandeja(app, idioma) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("[dstforge] bandeja: no se pudo crear el menú: {e}");
            return;
        }
    };

    let mut menu = builder.menu(&menu);

    menu = menu.on_menu_event(|app, evento| {
        // `MenuId` es un tuple struct con el id en `.0` (muda 0.22).
        match evento.id().0.as_str() {
            "abrir" => mostrar_ventana(),
            "salir" => {
                // Marca el pedido de salida ANTES de terminar: así el handler
                // de CloseRequested (si llegara a emitirse) no oculta la
                // ventana y el proceso muere de verdad.
                SALIR_PEDIDO.store(true, std::sync::atomic::Ordering::Relaxed);
                app.exit(0);
            }
            _ => {}
        }
    });

    let menu = menu.on_tray_icon_event(|_tray, evento| {
        use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
        // Clic izquierdo ( pulsación, no soltado) → mostrar y enfocar la
        // ventana. El resto de eventos de la bandeja se ignoran.
        if let TrayIconEvent::Click {
            button,
            button_state,
            ..
        } = evento
        {
            if button == MouseButton::Left && button_state == MouseButtonState::Down {
                mostrar_ventana();
            }
        }
    });

    match menu.build(app) {
        Ok(icono) => {
            if let Ok(mut actual) = BANDEJA.lock() {
                *actual = Some(icono);
            }
            eprintln!("[dstforge] bandeja activada (minimizar_a_bandeja=true)");
        }
        Err(e) => eprintln!("[dstforge] no se pudo crear la bandeja: {e}"),
    }
}

/// Deja la bandeja en el estado que pide la preferencia `minimizar_a_bandeja`:
/// `true` → existe y visible (se crea si falta); `false` → oculta (se elimina
/// del area de notificación). Idempotente: se puede llamar en cada guardado de
/// preferencias sin efectos secundarios repetidos.
///
/// v2.2 lote 7: el menú contextual se REFLEJA EN VIVO en el idioma dado. Si la
/// bandeja ya existe, se reemplaza su menú in-place con `set_menu(Some(..))`
/// (el `TrayIcon` NO se recrea: el icono no parpadea) al cambiar `idioma`.
pub fn sincronizar_bandeja(activa: bool, idioma: ui_prefs::Idioma) {
    let Some(app) = APP_HANDLE.get().cloned() else {
        return;
    };
    if !activa {
        if let Ok(mut ban) = BANDEJA.lock() {
            if let Some(icono) = ban.as_ref() {
                let _ = icono.set_visible(false);
            }
            *ban = None;
        }
        return;
    }
    let existe = BANDEJA
        .lock()
        .map(|ban| {
            match ban.as_ref() {
                Some(icono) => {
                    let _ = icono.set_visible(true);
                    // Menú en vivo en el nuevo idioma: mismo TrayIcon, nuevo menú.
                    match construir_menu_bandeja(&app, idioma) {
                        Ok(menu) => {
                            if let Err(e) = icono.set_menu(Some(menu)) {
                                eprintln!("[dstforge] bandeja: no se pudo actualizar el menú: {e}");
                            }
                        }
                        Err(e) => {
                            eprintln!("[dstforge] bandeja: no se pudo reconstruir el menú: {e}");
                        }
                    }
                    true
                }
                None => false,
            }
        })
        .unwrap_or(false);
    if !existe {
        crear_bandeja(&app, idioma);
    }
}

/// Intervalo mínimo entre dos escrituras del estado de la ventana: los
/// eventos Moved/Resized se disparan de forma continua al arrastrar o
/// redimensionar, así que se limitan a ~3 escrituras por segundo.
const INTERVALO_GUARDADO: Duration = Duration::from_millis(300);

/// FFI directo a `dwmapi.dll` y `user32.dll` para el tema oscuro y el efecto
/// Acrylic con tinte azul oscuro. Se usa en vez de `window.set_effects(...)`
/// de Tauri, que puede sobrescribir los atributos DWM y provocar el fondo gris
/// plano.
#[cfg(windows)]
mod dwm {
    use std::ffi::c_void;

    /// `DWMWA_USE_IMMERSIVE_DARK_MODE`: titlebar/scrollbars en modo oscuro.
    pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

    /// `ACCENT_ENABLE_ACRYLICBLURBEHIND` (valor 4 de `ACCENT_STATE`): desenfoque
    /// real del contenido que hay detrás de la ventana (Acrylic).
    pub const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
    /// `ACCENT_DISABLED` (valor 0 de `ACCENT_STATE`): quitar el efecto de
    /// acento por completo (fondo sólido; el tema lo pinta el CSS con
    /// `body.sin-transparencia`).
    pub const ACCENT_DISABLED: u32 = 0;
    /// `ACCENT.flags = 2`: habilita la animación del borde del acento.
    pub const ACCENT_FLAGS_ANIMATION: u32 = 2;
    /// Tinte azul oscuro Acrylic en formato DWORD 0xAARRGGBB:
    /// A=155 (0x9B), R=11 (0x0B), G=24 (0x18), B=48 (0x30) → 0x9B30180B.
    pub const ACRYLIC_TINT: u32 = 0x9B_30_18_0B;

    /// `WINDOWCOMPOSITIONATTRIBDATA` de `user32.dll`: struct que se pasa a
    /// `SetWindowCompositionAttribute` para aplicar el acento Acrylic.
    #[repr(C)]
    pub struct WindowCompositionAttributeData {
        pub attribute: u32,
        pub data: *const c_void,
        pub size_of_data: usize,
    }

    /// `ACCENT_POLICY` de `user32.dll`: política de acento para el efecto
    /// Acrylic (estado, flags, color del gradiente, id de animación).
    #[repr(C)]
    pub struct AccentPolicy {
        pub accent_state: u32,
        pub accent_flags: u32,
        pub gradient_color: u32,
        pub animation_id: u32,
    }

    /// Tipo de `SetWindowCompositionAttribute`: API NO documentada que MSVC no
    /// exporta en `user32.lib`, por lo que se resuelve en tiempo de ejecución
    /// con `GetProcAddress` (ver `aplicar_acrylic_dwm`).
    pub type FnSetWindowCompositionAttribute =
        unsafe extern "system" fn(*mut c_void, *const WindowCompositionAttributeData) -> i32;

    #[link(name = "dwmapi")]
    extern "system" {
        pub fn DwmSetWindowAttribute(
            hwnd: *mut c_void,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        /// `GetModuleHandleA`: obtiene el HMODULE de una DLL ya cargada
        /// (user32.dll siempre está cargada en un proceso de Windows).
        pub fn GetModuleHandleA(lpModuleName: *const std::os::raw::c_char) -> *mut c_void;

        /// `GetProcAddress`: resuelve la dirección de `SetWindowCompositionAttribute`
        /// dentro de user32.dll (no está en el import library de MSVC).
        pub fn GetProcAddress(
            hModule: *mut c_void,
            lpProcName: *const std::os::raw::c_char,
        ) -> *mut c_void;
    }
}

fn main() {
    // 1) Runtime tokio para el servidor axum: se crea ANTES de Tauri para
    //    hacer el bind a 127.0.0.1:0 y conocer el puerto real antes de
    //    crear/apuntar la ventana.
    let runtime = tokio::runtime::Runtime::new()
        .expect("[dstforge] no se pudo crear el runtime de tokio");

    // 2) Token CSRF por sesión (uuid v4): se inyecta en index.html como
    //    __SESSION_TOKEN__, igual que `_SESSION_TOKEN` de limpieza.py, para
    //    que static/app.js (que lo lee del <meta name="session-token">) sea
    //    100% compatible.
    let token = uuid::Uuid::new_v4().to_string();

    // 3) Micro-servidor local en 127.0.0.1:{puerto efímero}.
    let (puerto, _servidor) = server::iniciar(token, &runtime)
        .expect("[dstforge] no se pudo arrancar el servidor local en 127.0.0.1");

    // 4) App Tauri: la ventana «main» (declarada en tauri.conf.json con
    //    «create: false», oculta para evitar el flash en blanco) se crea aquí
    //    una sola vez y se apunta al servidor local.
    tauri::Builder::default()
        .setup(move |app| {
            // Handle global para el apagado limpio tras re-elevar (UAC) desde
            // `POST /api/sistema/elevar` (ver `diagnostico::api_elevar`).
            diagnostico::registrar_app_handle(app.handle());

            // URL del micro-servidor local al que se apunta la ventana.
            let url_servidor = format!("http://127.0.0.1:{puerto}/");

            // La ventana «main» ya NO la crea Tauri al arrancar («create:
            // false» en tauri.conf.json): se construye AQUÍ una única vez
            // desde su configuración con `WebviewWindowBuilder::from_config`.
            // Antes Tauri la creaba automáticamente y, en modo elevado, se
            // destruía y recreaba con el mismo label «main»; como `destroy()`
            // es asíncrono, la webview vieja aún vivía al crear la nueva y se
            // producía el pánico determinista «webview with label main already
            // exists». Crearla una sola vez (con su `data_directory` elevado
            // encadenado ANTES de `build()`) elimina ese ciclo por completo.
            let win_cfg = app
                .config()
                .app
                .windows
                .first()
                .ok_or("falta la ventana «main» en app.windows de tauri.conf.json")?;
            let mut builder = tauri::WebviewWindowBuilder::from_config(app, win_cfg)?;

            // Instancia elevada: la webview usa una carpeta de datos SEPARADA
            // (`%LOCALAPPDATA%\DSTForge\webview_admin`) para no disputar el
            // bloqueo del WebView2 por defecto con la instancia no elevada que
            // relanzó vía UAC (evita access violations al compartir la carpeta
            // EBWebView entre dos procesos). Se encadena en el builder ANTES de
            // `build()`, de modo que la ventana nace ya con esa carpeta.
            #[cfg(windows)]
            if config::es_admin() {
                let carpeta = std::env::var("LOCALAPPDATA")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|_| std::path::PathBuf::from("."))
                    .join(config::NOMBRE_CARPETA_APPDATA)
                    .join("webview_admin");
                std::fs::create_dir_all(&carpeta).map_err(|e| {
                    tauri::Error::Io(std::io::Error::new(
                        e.kind(),
                        format!("no se pudo crear {}: {e}", carpeta.display()),
                    ))
                })?;
                eprintln!(
                    "[dstforge] instancia elevada: webview con data_directory={}",
                    carpeta.display()
                );
                builder = builder.data_directory(carpeta);
            }

            let ventana = builder.build()?;

            // Tema oscuro DWM forzado (evita que el titlebar/scrollbars nazcan
            // en modo claro sobre el Acrylic).
            let _ = ventana.set_theme(Some(tauri::Theme::Dark));

            // Tema oscuro DWM + efecto Acrylic azul oscuro real vía FFI directo
            // a dwmapi.dll/user32.dll (ver `mod dwm` y `aplicar_acrylic_dwm`).
            // Se retira a propósito `window.set_effects(...)`: Tauri v2.13
            // reescribe los atributos DWM con su propio pipeline y era la causa
            // del fondo gris plano. El resultado se imprime en stderr con
            // prefijo `[dstforge]` para diagnóstico.
            //
            // El HWND crudo se guarda en `HWND_PRINCIPAL` para que
            // `POST /api/ui/preferencias` pueda aplicar/quitar el Acrylic en
            // vivo cuando cambia la preferencia `transparencia`.
            #[cfg(windows)]
            if let Ok(hwnd) = ventana.hwnd() {
                // En windows-rs 0.58 el puntero crudo del HWND vive en `.0`
                // (`*mut c_void`); se normaliza a `isize` para el shared static.
                HWND_PRINCIPAL.store(hwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);
            }

            // Handle global para enrutar trabajo EN VIVO al hilo principal
            // (conmutación de Acrylic desde POST /api/ui/preferencias).
            let _ = APP_HANDLE.set(app.handle().clone());

            // Las preferencias de UI deciden el efecto de la ventana:
            // `transparencia=true` → Acrylic (comportamiento por defecto);
            // `false` → fondo sólido (`desactivar_acrylic_dwm` + clase
            // `sin-transparencia` en el frontend). Mismo código en la instancia
            // normal y en la elevada (ambas leen el mismo ui_prefs.json).
            #[cfg(windows)]
            {
                let prefs = ui_prefs::cargar();
                let hwnd = HWND_PRINCIPAL.load(std::sync::atomic::Ordering::Relaxed);
                if prefs.transparencia {
                    aplicar_acrylic_dwm(hwnd);
                } else {
                    desactivar_acrylic_dwm(hwnd);
                }

                // v2.5: la bandeja del sistema es OPCIONAL y arranca apagada
                // salvo que la preferencia `minimizar_a_bandeja` ya esté activa
                // en ui_prefs.json. Se crea en el hilo principal (el builder de
                // TrayIcon exige hilo con bucle de mensajes: `setup` corre en él).
                sincronizar_bandeja(prefs.minimizar_a_bandeja, prefs.idioma);
            }

            // Restaurar tamaño, posición y maximizado de la sesión anterior
            // (%LOCALAPPDATA%\DSTForge\dstforge_window.json).
            restaurar_estado_ventana(&ventana);

            // Apuntar la ventana a http://127.0.0.1:{puerto}/. El servidor axum
            // ya completó TcpListener::bind("127.0.0.1:0") antes de crear la
            // app Tauri (ver main()), así que el puerto es real y el bind ya
            // está a la escucha: no hay carrera en arranque en frío.
            match url_servidor.parse::<tauri::Url>() {
                Ok(destino) => {
                    if let Err(err) = ventana.navigate(destino) {
                        eprintln!("[dstforge] no se pudo navegar a {url_servidor}: {err}");
                    }
                }
                Err(err) => eprintln!("[dstforge] URL inválida {url_servidor}: {err}"),
            }

            // Recordar tamaño/posición/maximizado al mover, redimensionar y
            // cerrar (escritura atómica en la carpeta de datos).
            registrar_persistencia_estado(ventana.clone());

            // Mostrar la ventana al final, tras aplicar tema, acrylic y
            // geometría (nace oculta: «visible: false» en tauri.conf.json).
            let _ = ventana.show();

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("[dstforge] error al ejecutar la app Tauri");

    // run() ha devuelto = la app terminó; al soltar «runtime» se cancela el
    // servidor axum (el JoinHandle vive dentro de él).
}

/// Aplica el tema oscuro y el efecto Acrylic con tinte azul oscuro al HWND de
/// la ventana mediante FFI directo (ver `mod dwm`):
/// 1. `DwmSetWindowAttribute(hwnd, 20, &1i32)` — DWMWA_USE_IMMERSIVE_DARK_MODE
///    (titlebar/scrollbars oscuros);
/// 2. `SetWindowCompositionAttribute(hwnd, {19, ACCENT_POLICY})` — efecto
///    Acrylic real (ACCENT_ENABLE_ACRYLICBLURBEHIND = 4, flags = 2, tinte
///    azul oscuro 0x9B30180B = A155/R11/G24/B48, animation_id = 0).
/// El resultado de cada llamada se imprime en stderr con prefijo `[dstforge]`.
/// El HWND llega como `isize` crudo (lo guarda `setup()` en `HWND_PRINCIPAL`)
/// para poder re-aplicarlo en vivo desde `POST /api/ui/preferencias`.
#[cfg(windows)]
pub fn aplicar_acrylic_dwm(hwnd_isize: isize) {
    use std::ffi::c_void;
    use std::mem::size_of;

    use dwm::{
        DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, GetModuleHandleA, GetProcAddress,
        AccentPolicy, FnSetWindowCompositionAttribute, WindowCompositionAttributeData,
        ACCENT_ENABLE_ACRYLICBLURBEHIND, ACCENT_FLAGS_ANIMATION, ACRYLIC_TINT,
    };

    if hwnd_isize == 0 {
        eprintln!("[dstforge] aplicar_acrylic_dwm: HWND no disponible (aún no creada)");
        return;
    }
    // HWND de windows-rs es un tuple struct: el puntero crudo vive en .0.
    let ptr = hwnd_isize as *mut c_void;

    // 1) Modo oscuro inmersivo (titlebar y scrollbars de la ventana).
    let oscuro: i32 = 1;
    let _hr = unsafe {
        DwmSetWindowAttribute(
            ptr,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &oscuro as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        )
    };

    // 2) Acrylic azul oscuro real vía SetWindowCompositionAttribute: el DWM
    //    desenfoca el contenido que hay detrás de la ventana y le superpone el
    //    tinte 0x9B30180B (A=155, R=11, G=24, B=48). La función no está en el
    //    import library de MSVC, así que se resuelve con GetProcAddress.
    let user32 = unsafe { GetModuleHandleA(b"user32\0".as_ptr() as *const std::os::raw::c_char) };
    let simbo = unsafe {
        GetProcAddress(
            user32,
            b"SetWindowCompositionAttribute\0".as_ptr() as *const std::os::raw::c_char,
        )
    };
    if simbo.is_null() {
        eprintln!(
            "[dstforge] SWCA no disponible: GetProcAddress(user32, SetWindowCompositionAttribute) devolvió null"
        );
        return;
    }
    let swca: FnSetWindowCompositionAttribute = unsafe { std::mem::transmute(simbo) };
    let accent = AccentPolicy {
        accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
        accent_flags: ACCENT_FLAGS_ANIMATION,
        gradient_color: ACRYLIC_TINT,
        animation_id: 0,
    };
    let data = WindowCompositionAttributeData {
        attribute: 19, // WCA_ACCENT_POLICY
        data: &accent as *const AccentPolicy as *const c_void,
        size_of_data: size_of::<AccentPolicy>(),
    };
    let res = unsafe { swca(ptr, &data) };
    eprintln!("[dstforge] SWCA (acrylic) ok={res} hwnd={hwnd_isize}");
}

/// Quita el efecto de acento (Acrylic) del HWND `hwnd_isize` mediante
/// `SetWindowCompositionAttribute` con `ACCENT_DISABLED` (accent_state = 0,
/// gradient_color = 0): la ventana pasa a fondo SÓLIDO y el frontend activa el
/// tema sólido (`body.sin-transparencia`). `0` = no-op defensivo (ventana aún
/// no creada). El resultado se imprime en stderr con prefijo `[dstforge]`.
#[cfg(windows)]
pub fn desactivar_acrylic_dwm(hwnd_isize: isize) {
    use std::ffi::c_void;
    use std::mem::size_of;

    use dwm::{
        GetModuleHandleA, GetProcAddress, AccentPolicy, FnSetWindowCompositionAttribute,
        WindowCompositionAttributeData, ACCENT_DISABLED,
    };

    if hwnd_isize == 0 {
        eprintln!("[dstforge] desactivar_acrylic_dwm: HWND no disponible (aún no creada)");
        return;
    }
    let ptr = hwnd_isize as *mut c_void;

    let user32 = unsafe { GetModuleHandleA(b"user32\0".as_ptr() as *const std::os::raw::c_char) };
    let simbo = unsafe {
        GetProcAddress(
            user32,
            b"SetWindowCompositionAttribute\0".as_ptr() as *const std::os::raw::c_char,
        )
    };
    if simbo.is_null() {
        eprintln!(
            "[dstforge] SWCA no disponible: GetProcAddress(user32, SetWindowCompositionAttribute) devolvió null"
        );
        return;
    }
    let swca: FnSetWindowCompositionAttribute = unsafe { std::mem::transmute(simbo) };

    // accent_state = ACCENT_DISABLED (0): el DWM deja de pintar el acento y la
    // ventana pasa a fondo sólido (el CSS activa el tema `sin-transparencia`).
    let accent = AccentPolicy {
        accent_state: ACCENT_DISABLED,
        accent_flags: 0,
        gradient_color: 0,
        animation_id: 0,
    };
    let data = WindowCompositionAttributeData {
        attribute: 19, // WCA_ACCENT_POLICY
        data: &accent as *const AccentPolicy as *const c_void,
        size_of_data: size_of::<AccentPolicy>(),
    };
    let res = unsafe { swca(ptr, &data) };
    eprintln!("[dstforge] SWCA (disabled) ok={res} hwnd={hwnd_isize}");
}

/// Restaura tamaño, posición y estado maximizado guardados en la sesión
/// anterior. Ante cualquier fallo (archivo ausente/corrupto, monitor
/// desconectado…) la app arranca con los valores de tauri.conf.json.
/// Las coordenadas extremas (ventana minimizada: -32000, -32000) se descartan
/// y los tamaños se garantizan >= 960x640 (ver `config::sanear_estado`).
fn restaurar_estado_ventana(ventana: &WebviewWindow<tauri::Wry>) {
    let Some(estado) = config::cargar_estado_ventana().map(config::sanear_estado) else {
        return; // primera ejecución o estado ilegible: valores por defecto
    };

    // Tamaño interior (físico): primero el tamaño, luego la posición.
    if let (Some(ancho), Some(alto)) = (estado.ancho, estado.alto) {
        if ancho > 0 && alto > 0 {
            if let Err(err) = ventana.set_size(tauri::Size::Physical(
                tauri::PhysicalSize::new(ancho, alto),
            )) {
                eprintln!("[dstforge] no se pudo restaurar el tamaño: {err}");
            }
        }
    }
    // Posición exterior (física).
    if let (Some(x), Some(y)) = (estado.x, estado.y) {
        if let Err(err) = ventana.set_position(tauri::Position::Physical(
            tauri::PhysicalPosition::new(x, y),
        )) {
            eprintln!("[dstforge] no se pudo restaurar la posición: {err}");
        }
    }
    if estado.maximizado {
        if let Err(err) = ventana.maximize() {
            eprintln!("[dstforge] no se pudo maximizar la ventana: {err}");
        }
    }
}

/// Registra los eventos de ventana para persistir el estado:
/// - Moved/Resized: guardado con throttle (300 ms); al maximizar/restaurar
///   Windows también emite Resized, así que el estado queda cubierto;
/// - CloseRequested: guardado forzado (el usuario cierra la app).
///
/// v2.5: si la preferencia `minimizar_a_bandeja` está activa, el
/// `CloseRequested` OCULTA la ventana en vez de cerrar el proceso (`hide()` +
/// `prevent_close()`), y el proceso sigue vivo en la bandeja. Se lee la
/// preferencia DEL DISCO en cada cierre para reflejar cambios hechos en vivo
/// sin recargar la app. Sólo se oculta si la bandeja existe de verdad (si su
/// creación falló, se cierra normal y el proceso muere: nunca queda una app
/// inalcanzable). El menú «Salir» fija `SALIR_PEDIDO` y fuerza el cierre real.
fn registrar_persistencia_estado(ventana: WebviewWindow<tauri::Wry>) {
    // «Último guardado» inicializado en el pasado para que el primer evento
    // dispare siempre una escritura.
    let ultimo_guardado = Mutex::new(Instant::now() - INTERVALO_GUARDADO);

    // El listener vive 'static: el closure debe poseer su propia copia del
    // manejador de ventana (el receptor de on_window_event sigue siendo el
    // original, que sólo se toma prestado).
    let receptor = ventana.clone();
    ventana.on_window_event(move |evento| {
        let debe_guardar = match evento {
            WindowEvent::CloseRequested { api, .. } => {
                let hay_bandeja = BANDEJA
                    .lock()
                    .map(|ban| ban.is_some())
                    .unwrap_or(false);
                let ocultar = hay_bandeja
                    && !SALIR_PEDIDO.load(std::sync::atomic::Ordering::Relaxed)
                    && ui_prefs::cargar().minimizar_a_bandeja;
                if ocultar {
                    api.prevent_close();
                    let _ = receptor.hide();
                    return;
                }
                true
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                let mut ultimo = ultimo_guardado
                    .lock()
                    .unwrap_or_else(|envenenado| envenenado.into_inner());
                if ultimo.elapsed() >= INTERVALO_GUARDADO {
                    *ultimo = Instant::now();
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if debe_guardar {
            guardar_estado_actual(&receptor);
        }
    });
}

/// Lee el estado actual de la ventana y lo persiste de forma atómica en
/// `%LOCALAPPDATA%\DSTForge\dstforge_window.json`. Nunca lanza.
/// Si la ventana está minimizada se IGNORA el guardado: Windows reporta
/// posiciones extremas (-32000, -32000) y tamaños irreales que corromperían
/// la sesión siguiente.
fn guardar_estado_actual(ventana: &WebviewWindow<tauri::Wry>) {
    if ventana.is_minimized().unwrap_or(false) {
        return;
    }
    let posicion = ventana.outer_position().ok();
    let tamano = ventana.inner_size().ok();
    let estado = config::EstadoVentana {
        x: posicion.map(|p| p.x),
        y: posicion.map(|p| p.y),
        ancho: tamano.map(|t| t.width),
        alto: tamano.map(|t| t.height),
        maximizado: ventana.is_maximized().unwrap_or(false),
    };
    config::guardar_estado_ventana(&estado);
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (v2.2 lote 7: etiquetas de bandeja por idioma)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas_bandeja {
    use crate::ui_prefs::Idioma;

    /// Las etiquetas del menú de bandeja son EXACTAS por idioma y ES/EN son
    /// distintas entre sí (el reemplazo en vivo del menú depende de esto).
    #[test]
    fn textos_bandeja_para_es_y_en_exactos_y_distintos() {
        let es = super::textos_bandeja_para(Idioma::Es);
        let en = super::textos_bandeja_para(Idioma::En);
        assert_eq!(es, ("DSTForge", "Abrir DSTForge", "Salir"));
        assert_eq!(en, ("DSTForge", "Open DSTForge", "Exit"));
        assert_ne!(es.1, en.1, "«Abrir/Open» debe diferir por idioma");
        assert_ne!(es.2, en.2, "«Salir/Exit» debe diferir por idioma");
    }
}