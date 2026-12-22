// DSTForge v2.0.0 — script de compilación de Tauri.
// Genera el contexto de la app (tauri://localhost, iconos, permisos).
// Al no haber frontendDist, no se embeben assets desde aquí: el frontend se
// embebe a mano en src/server.rs con include_str!/include_bytes!.
fn main() {
    tauri_build::build()
}
