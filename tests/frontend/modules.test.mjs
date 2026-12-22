import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { crearContextoFrontend } from "./harness.mjs";

const aPlano = (v) => structuredClone(v);

describe("actualizaciones.js", () => {
  it("actColaActiva() refleja ACTUALIZACIONES.estado.activo", () => {
    const h = crearContextoFrontend(["core.js", "actualizaciones.js"]);
    assert.equal(h.ctx.actColaActiva(), false);

    h.evalExpr("ACTUALIZACIONES.estado = { activo: false }");
    assert.equal(h.ctx.actColaActiva(), false);

    h.evalExpr("ACTUALIZACIONES.estado = { activo: true }");
    assert.equal(h.ctx.actColaActiva(), true);
  });

  it("actDatosVisibles() filtra por búsqueda (nombre/id) y toggle mostrarDesconocidas", () => {
    const h = crearContextoFrontend(["core.js", "actualizaciones.js"]);
    h.evalExpr(`
      ACTUALIZACIONES.lista = [
        { id: "Git.Git", nombre: "Git", version_desconocida: false },
        { id: "Mozilla.Firefox", nombre: "Firefox", version_desconocida: false },
        { id: "Custom.App", nombre: "Herramienta Unknown", version_desconocida: true }
      ];
    `);

    // Por defecto mostrarDesconocidas=false oculta version_desconocida
    assert.deepEqual(
      aPlano(h.ctx.actDatosVisibles().map((x) => x.id)),
      ["Git.Git", "Mozilla.Firefox"]
    );

    // Búsqueda por nombre (insensible a mayúsculas y con espacios)
    h.evalExpr('ACTUALIZACIONES.filtro = "  fire "');
    assert.deepEqual(
      aPlano(h.ctx.actDatosVisibles().map((x) => x.id)),
      ["Mozilla.Firefox"]
    );

    // Búsqueda por id
    h.evalExpr('ACTUALIZACIONES.filtro = "git.git"');
    assert.deepEqual(
      aPlano(h.ctx.actDatosVisibles().map((x) => x.id)),
      ["Git.Git"]
    );

    // Activando mostrarDesconocidas aparece el elemento con versión desconocida
    h.evalExpr('ACTUALIZACIONES.filtro = ""; ACTUALIZACIONES.mostrarDesconocidas = true;');
    assert.equal(h.ctx.actDatosVisibles().length, 3);
  });

  it("actContador() cubre todos los estados y el sufijo de filtro", () => {
    const h = crearContextoFrontend(["core.js", "actualizaciones.js"]);
    assert.equal(h.ctx.actContador(), h.i18n.es.sin_buscar_todavia);

    h.evalExpr("ACTUALIZACIONES.winget = false");
    assert.equal(h.ctx.actContador(), h.i18n.es.winget_no_disponible);

    h.evalExpr("ACTUALIZACIONES.winget = true; ACTUALIZACIONES.cargando = true;");
    assert.equal(h.ctx.actContador(), h.i18n.es.consultando_winget);

    h.evalExpr("ACTUALIZACIONES.cargando = false; ACTUALIZACIONES.lista = [];");
    assert.equal(h.ctx.actContador(), h.i18n.es.todo_actualizado);

    h.evalExpr('ACTUALIZACIONES.lista = [{ id: "A", nombre: "App A", version_desconocida: false }];');
    assert.equal(h.ctx.actContador(), "1 disponible");

    h.evalExpr(`
      ACTUALIZACIONES.lista = [
        { id: "A", nombre: "Alpha", version_desconocida: false },
        { id: "B", nombre: "Beta", version_desconocida: false }
      ];
    `);
    assert.equal(h.ctx.actContador(), "2 disponibles");

    h.evalExpr('ACTUALIZACIONES.filtro = "alpha"');
    assert.equal(h.ctx.actContador(), "2 disponibles · mostrando 1");
  });

  it("normalizarNombreJS() y ordenNaturalNombres() normalizan acentos y dejan dígitos al final", () => {
    const h = crearContextoFrontend(["core.js", "actualizaciones.js"]);
    assert.equal(h.ctx.normalizarNombreJS("ÁÉÍÓÚ ÜÑÇ"), "aeiou unc");
    assert.equal(h.ctx.normalizarNombreJS(null), "");

    const entrada = ["7-Zip", "WinRAR", "10-Tool", "2-Tool", "Ábaco", "blender"];
    const ordenado = [...entrada].sort((a, b) => h.ctx.ordenNaturalNombres(a, b));
    assert.deepEqual(ordenado, ["Ábaco", "blender", "WinRAR", "2-Tool", "7-Zip", "10-Tool"]);
    assert.equal(h.ctx.ordenNaturalNombres("Git", "git"), 0);
  });

  it("mosaicoIniciales() usa mapa explícito y genera iniciales limpias como fallback", () => {
    const h = crearContextoFrontend(["core.js", "actualizaciones.js"]);
    assert.equal(h.ctx.mosaicoIniciales("Rustlang.Rustup", "Rustup"), "Rs");
    assert.equal(h.ctx.mosaicoIniciales("Python.PythonInstallManager", "Python"), "Py");
    assert.equal(h.ctx.mosaicoIniciales("Custom.Uno", "Visual Studio"), "VS");
    assert.equal(h.ctx.mosaicoIniciales("Custom.Dos", "7-Zip"), "7Z");
    assert.equal(h.ctx.mosaicoIniciales("Custom.Tres", "Obsidian"), "O");
    assert.equal(h.ctx.mosaicoIniciales("", ""), "?");
  });

  it("drvBadgeAntiguedad() devuelve clase y texto traducido o fallback escapado", () => {
    const h = crearContextoFrontend(["core.js", "actualizaciones.js"]);
    assert.equal(
      h.ctx.drvBadgeAntiguedad({ antiguedad: "reciente" }),
      '<span class="badge badge-ok">Reciente</span>'
    );
    assert.equal(
      h.ctx.drvBadgeAntiguedad({ antiguedad: "al_dia" }),
      '<span class="badge badge-info">Al día</span>'
    );
    assert.equal(
      h.ctx.drvBadgeAntiguedad({ antiguedad: "antiguo" }),
      '<span class="badge badge-warn">Antiguo (&gt;18 m)</span>'
    );
    assert.equal(
      h.ctx.drvBadgeAntiguedad({ antiguedad: "sin_fecha" }),
      '<span class="badge badge-muted">Sin fecha</span>'
    );
    assert.equal(
      h.ctx.drvBadgeAntiguedad({ antiguedad: "custom", antiguedad_txt: "<script>" }),
      '<span class="badge badge-muted">&lt;script&gt;</span>'
    );

    h.evalExpr('IDIOMA = "en"');
    assert.equal(
      h.ctx.drvBadgeAntiguedad({ antiguedad: "antiguo" }),
      '<span class="badge badge-warn">Outdated (18m+)</span>'
    );
  });
});

describe("resumen.js", () => {
  it("compInstantaneas() calcula deltas de espacio, RAM, porcentaje e inicios", () => {
    const h = crearContextoFrontend(["core.js", "resumen.js"]);
    const comp = h.ctx.compInstantaneas(
      {
        disco_libre_bytes: 1000,
        ram_usada_bytes: 8000,
        ram_porcentaje: 60,
        inicio_activos: 12,
      },
      {
        disco_libre_bytes: 3500,
        ram_usada_bytes: 6000,
        ram_porcentaje: 45,
        inicio_activos: 9,
      }
    );
    assert.deepEqual(aPlano(comp), {
      espacio: 2500,
      ram: 2000,
      ramPct: -15,
      inicios: -3,
    });
  });

  it("fmtSignedBytes() y fmtSignedInt() aplican signos +, − y ±", () => {
    const h = crearContextoFrontend(["core.js", "resumen.js"]);
    assert.equal(h.ctx.fmtSignedBytes(2048), "+2.0 KB");
    assert.equal(h.ctx.fmtSignedBytes(-1024), "\u22121.0 KB");
    assert.equal(h.ctx.fmtSignedBytes(0), "\u00b10 B");

    assert.equal(h.ctx.fmtSignedInt(5), "+5");
    assert.equal(h.ctx.fmtSignedInt(-3), "\u22123");
    assert.equal(h.ctx.fmtSignedInt(0), "\u00b10");
    assert.equal(h.ctx.fmtSignedInt(null), "\u00b10");
  });

  it("estadoSemaforoSmart() evalúa err, warn y ok según umbrales SMART", () => {
    const h = crearContextoFrontend(["core.js", "resumen.js"]);
    assert.deepEqual(
      aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", temperatura_c: 40, desgaste_pct: 5 })),
      { cls: "ok", etiqueta: "Saludable" }
    );
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Warning" })), {
      cls: "warn",
      etiqueta: "Alerta",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", temperatura_c: 65 })), {
      cls: "warn",
      etiqueta: "Alerta",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", desgaste_pct: 80 })), {
      cls: "warn",
      etiqueta: "Alerta",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Unhealthy" })), {
      cls: "err",
      etiqueta: "Crítico",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", temperatura_c: 75 })), {
      cls: "err",
      etiqueta: "Crítico",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", desgaste_pct: 95 })), {
      cls: "err",
      etiqueta: "Crítico",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", critical_warning: 1 })), {
      cls: "err",
      etiqueta: "Crítico",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({ salud: "Healthy", errores_medios: 2 })), {
      cls: "err",
      etiqueta: "Crítico",
    });
    assert.deepEqual(aPlano(h.ctx.estadoSemaforoSmart({})), { cls: "ok", etiqueta: "OK" });
  });

  it("almNombreCarpeta(), almNombreArchivo() y histEtiquetaGB() manejan rutas y precisión", () => {
    const h = crearContextoFrontend(["core.js", "resumen.js"]);
    assert.equal(h.ctx.almNombreCarpeta("C:\\Users\\Demo\\file.bin"), "C:\\Users\\Demo");
    assert.equal(h.ctx.almNombreCarpeta("C:\\Users\\Demo\\"), "C:\\Users");
    assert.equal(h.ctx.almNombreCarpeta("/var/log/app.log"), "/var/log");
    assert.equal(h.ctx.almNombreCarpeta("solo.txt"), "solo.txt");
    assert.equal(h.ctx.almNombreCarpeta(null), "");

    assert.equal(h.ctx.almNombreArchivo("C:\\Users\\Demo\\file.bin"), "file.bin");
    assert.equal(h.ctx.almNombreArchivo("/var/log/app.log"), "app.log");
    assert.equal(h.ctx.almNombreArchivo("solo.txt"), "solo.txt");
    assert.equal(h.ctx.almNombreArchivo(null), "");

    assert.equal(h.ctx.histEtiquetaGB(0), "0.0");
    assert.equal(h.ctx.histEtiquetaGB(9.94), "9.9");
    assert.equal(h.ctx.histEtiquetaGB(10), "10");
    assert.equal(h.ctx.histEtiquetaGB(123.6), "124");
  });
});

describe("red.js", () => {
  it("dnsOrigenTxt() traduce orígenes estáticos y preserva otros valores", () => {
    const h = crearContextoFrontend(["core.js", "red.js"]);
    assert.equal(h.ctx.dnsOrigenTxt("Estático"), "Estático");
    assert.equal(h.ctx.dnsOrigenTxt("Estático (manual)"), "Estático (manual)");
    assert.equal(h.ctx.dnsOrigenTxt("DHCP"), "DHCP");
    assert.equal(h.ctx.dnsOrigenTxt(null), "");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.dnsOrigenTxt("Estático"), "Static");
    assert.equal(h.ctx.dnsOrigenTxt("Estático (manual)"), "Static (manual)");
    assert.equal(h.ctx.dnsOrigenTxt("DHCP"), "DHCP");
  });

  it("redPuertosFiltradas() filtra por estado y búsqueda libre", () => {
    const h = crearContextoFrontend(["core.js", "red.js"]);
    assert.deepEqual(aPlano(h.ctx.redPuertosFiltradas()), []);

    h.evalExpr(`
      RED.puertos = {
        conexiones: [
          { puerto_local: 8080, direccion_local: "127.0.0.1", direccion_remota: "0.0.0.0", puerto_remoto: 0, estado: "Listen", pid: 100, proceso: "dstforge.exe" },
          { puerto_local: 51234, direccion_local: "192.168.1.5", direccion_remota: "1.1.1.1", puerto_remoto: 443, estado: "Established", pid: 200, proceso: "firefox.exe" },
          { puerto_local: 51235, direccion_local: "192.168.1.5", direccion_remota: "8.8.8.8", puerto_remoto: 53, estado: "TimeWait", pid: 300, proceso: "svchost.exe" }
        ]
      };
    `);

    // Por defecto filtroPuertos="listen"
    assert.deepEqual(
      aPlano(h.ctx.redPuertosFiltradas().map((c) => c.pid)),
      [100]
    );

    h.evalExpr('RED.filtroPuertos = "established"');
    assert.deepEqual(
      aPlano(h.ctx.redPuertosFiltradas().map((c) => c.pid)),
      [200]
    );

    h.evalExpr('RED.filtroPuertos = "todas"; RED.busquedaPuertos = "8.8.8.8";');
    assert.deepEqual(
      aPlano(h.ctx.redPuertosFiltradas().map((c) => c.pid)),
      [300]
    );

    h.evalExpr('RED.busquedaPuertos = "DSTFORGE"');
    assert.deepEqual(
      aPlano(h.ctx.redPuertosFiltradas().map((c) => c.pid)),
      [100]
    );
  });

  it("redBadgeEstadoPuerto() asigna clase y texto según estado TCP", () => {
    const h = crearContextoFrontend(["core.js", "red.js"]);
    const bListen = h.ctx.redBadgeEstadoPuerto("Listen");
    assert.equal(bListen.tagName, "SPAN");
    assert.equal(bListen.className, "badge badge-info");
    assert.equal(bListen.textContent, "Listen");

    const bEst = h.ctx.redBadgeEstadoPuerto("Established");
    assert.equal(bEst.className, "badge badge-ok");
    assert.equal(bEst.textContent, "Established");

    const bOther = h.ctx.redBadgeEstadoPuerto("TimeWait");
    assert.equal(bOther.className, "badge badge-muted");
    assert.equal(bOther.textContent, "TimeWait");

    const bEmpty = h.ctx.redBadgeEstadoPuerto("");
    assert.equal(bEmpty.className, "badge badge-muted");
    assert.equal(bEmpty.textContent, "—");
  });
});

describe("sistema.js", () => {
  it("mantLabel() resuelve por acción, por etiqueta conocida o con fallback", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.equal(h.ctx.mantLabel({ accion: "sfc" }), "Comprobar integridad");
    assert.equal(h.ctx.mantLabel({ etiqueta: "Reiniciar Explorer" }), "Reiniciar Explorer");
    assert.equal(h.ctx.mantLabel({ accion: "otra", etiqueta: "Personalizada" }), "Personalizada");
    assert.equal(h.ctx.mantLabel({}), "Tarea");
    assert.equal(h.ctx.mantLabel(null), "Tarea");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.mantLabel({ accion: "sfc" }), "Check integrity");
    assert.equal(h.ctx.mantLabel({ etiqueta: "Reiniciar Explorer" }), "Restart Explorer");
    assert.equal(h.ctx.mantLabel(null), "Task");
  });

  it("evSevTxt() traduce severidades críticas/advertencia y hace passthrough", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.equal(h.ctx.evSevTxt("crítica"), "crítica");
    assert.equal(h.ctx.evSevTxt("advertencia"), "advertencia");
    assert.equal(h.ctx.evSevTxt(null), "crítica");
    assert.equal(h.ctx.evSevTxt("info"), "info");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.evSevTxt("crítica"), "Critical");
    assert.equal(h.ctx.evSevTxt("advertencia"), "Warning");
    assert.equal(h.ctx.evSevTxt(""), "Critical");
  });

  it("urlReporteDiagnostico() construye la URL con formato, privacidad y nota codificada", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.equal(
      h.ctx.urlReporteDiagnostico("", false, ""),
      "/api/sistema/reporte?formato=html&privacidad=0"
    );
    assert.equal(
      h.ctx.urlReporteDiagnostico(" JSON ", true, "  fallo & reinicio  "),
      "/api/sistema/reporte?formato=json&privacidad=1&nota=fallo%20%26%20reinicio"
    );
    assert.equal(
      h.ctx.urlReporteDiagnostico("txt", false, "   "),
      "/api/sistema/reporte?formato=txt&privacidad=0"
    );
  });

  it("winSatColor() devuelve el color correcto por rango de puntuación", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.equal(h.ctx.winSatColor(null), "#8b93a1");
    assert.equal(h.ctx.winSatColor("abc"), "#8b93a1");
    assert.equal(h.ctx.winSatColor(0), "#ff453a");
    assert.equal(h.ctx.winSatColor(4.9), "#ff453a");
    assert.equal(h.ctx.winSatColor(5.0), "#ff9f0a");
    assert.equal(h.ctx.winSatColor(7.49), "#ff9f0a");
    assert.equal(h.ctx.winSatColor(7.5), "#30d158");
    assert.equal(h.ctx.winSatColor(9.9), "#30d158");
  });

  it("datosInicioVisibles() filtra por origen y texto en nombre/comando", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.deepEqual(aPlano(h.ctx.datosInicioVisibles()), []);

    h.evalExpr(`
      SISTEMA.inicio = {
        ok: true,
        entradas: [
          { nombre: "OneDrive", comando: "C:\\\\OneDrive.exe", origen: "registro" },
          { nombre: "Discord", comando: "C:\\\\Update.exe --processStart Discord.exe" },
          { nombre: "Notas", comando: "C:\\\\notas.lnk", origen: "carpeta" },
          { nombre: "BackupTask", comando: "C:\\\\backup.ps1", origen: "tarea" }
        ]
      };
    `);

    assert.equal(h.ctx.datosInicioVisibles().length, 4);

    // Entradas sin `origen` cuentan como "registro"
    h.evalExpr('SISTEMA.filtroOrigen = "registro"');
    assert.deepEqual(
      aPlano(h.ctx.datosInicioVisibles().map((e) => e.nombre)),
      ["OneDrive", "Discord"]
    );

    h.evalExpr('SISTEMA.filtroOrigen = "todos"; SISTEMA.filtro = "update.exe";');
    assert.deepEqual(
      aPlano(h.ctx.datosInicioVisibles().map((e) => e.nombre)),
      ["Discord"]
    );
  });

  it("datosTareasVisibles() filtra por soloActivasTareas y búsqueda en nombre/autor", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.deepEqual(aPlano(h.ctx.datosTareasVisibles()), []);

    h.evalExpr(`
      SISTEMA.tareas = {
        ok: true,
        tareas: [
          { nombre: "Updater", autor: "VendorA", habilitada: true },
          { nombre: "Telemetry", autor: "VendorB", habilitada: false },
          { nombre: "Sync", autor: "VendorA", habilitada: true }
        ]
      };
    `);

    assert.equal(h.ctx.datosTareasVisibles().length, 3);

    h.evalExpr("SISTEMA.soloActivasTareas = true");
    assert.deepEqual(
      aPlano(h.ctx.datosTareasVisibles().map((t) => t.nombre)),
      ["Updater", "Sync"]
    );

    h.evalExpr('SISTEMA.filtroTareas = "vendora"');
    assert.equal(h.ctx.datosTareasVisibles().length, 2);

    h.evalExpr('SISTEMA.filtroTareas = "sync"');
    assert.deepEqual(
      aPlano(h.ctx.datosTareasVisibles().map((t) => t.nombre)),
      ["Sync"]
    );
  });

  it("discoTraeSmart() detecta cualquier sensor numérico válido incluyendo 0", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js"]);
    assert.equal(h.ctx.discoTraeSmart({}), false);
    assert.equal(
      h.ctx.discoTraeSmart({ temperatura_c: null, desgaste_pct: "", horas_encendido: undefined }),
      false
    );
    assert.equal(h.ctx.discoTraeSmart({ errores_lectura: 0 }), true);
    assert.equal(h.ctx.discoTraeSmart({ tbw_tb: 0 }), true);
    assert.equal(h.ctx.discoTraeSmart({ temperatura_c: 38 }), true);
    assert.equal(h.ctx.discoTraeSmart({ critical_warning: 0 }), true);
  });
});

describe("ajustes.js", () => {
  it("versionActualApp() lee SISTEMA.info.version o devuelve null", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js", "ajustes.js"]);
    assert.equal(h.ctx.versionActualApp(), null);

    h.evalExpr('SISTEMA.info = { version: "" }');
    assert.equal(h.ctx.versionActualApp(), null);

    h.evalExpr("SISTEMA.info = { version: 240 }");
    assert.equal(h.ctx.versionActualApp(), null);

    h.evalExpr('SISTEMA.info = { version: "2.4.0" }');
    assert.equal(h.ctx.versionActualApp(), "2.4.0");
  });

  it("fmtPublicado() formatea fechas RFC 3339 válidas y devuelve '' en entradas inválidas", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js", "ajustes.js"]);
    assert.equal(h.ctx.fmtPublicado(""), "");
    assert.equal(h.ctx.fmtPublicado(null), "");
    assert.equal(h.ctx.fmtPublicado("no-es-fecha"), "");

    const iso = "2026-12-20T15:30:00Z";
    const esFmt = h.ctx.fmtPublicado(iso);
    assert.equal(esFmt, new Date(iso).toLocaleString("es-ES"));

    h.evalExpr('IDIOMA = "en"');
    const enFmt = h.ctx.fmtPublicado(iso);
    assert.equal(enFmt, new Date(iso).toLocaleString("en-US"));
  });

  it("planTxt() traduce planes de energía conocidos y deja pasar otros", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js", "ajustes.js"]);
    assert.equal(h.ctx.planTxt("Equilibrado"), "Equilibrado");
    assert.equal(h.ctx.planTxt("Máximo rendimiento"), "Máximo rendimiento");
    assert.equal(h.ctx.planTxt("Plan personalizado"), "Plan personalizado");
    assert.equal(h.ctx.planTxt(null), "");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.planTxt("Equilibrado"), "Balanced");
    assert.equal(h.ctx.planTxt("Máximo rendimiento"), "Ultimate Performance");
    assert.equal(h.ctx.planTxt("Ahorro de batería"), "Power saver");
    assert.equal(h.ctx.planTxt("Alto rendimiento"), "High performance");
  });

  it("bloatNombre() resuelve claves i18n, nombres estáticos y passthrough por ID", () => {
    const h = crearContextoFrontend(["core.js", "sistema.js", "ajustes.js"]);
    assert.equal(h.ctx.bloatNombre("Microsoft.BingWeather"), "Bing Weather (Clima)");
    assert.equal(h.ctx.bloatNombre("Microsoft.Getstarted"), "Get Started (consejos)");
    assert.equal(h.ctx.bloatNombre("Microsoft.People"), "People (Contactos)");
    assert.equal(h.ctx.bloatNombre("Microsoft.Copilot"), "Copilot");
    assert.equal(h.ctx.bloatNombre("Clipchamp.Clipchamp"), "Clipchamp");
    assert.equal(h.ctx.bloatNombre("Vendor.UnknownApp"), "Vendor.UnknownApp");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.bloatNombre("Microsoft.BingWeather"), "Bing Weather");
    assert.equal(h.ctx.bloatNombre("Microsoft.Getstarted"), "Get Started (tips)");
    assert.equal(h.ctx.bloatNombre("Microsoft.People"), "People (Contacts)");
  });
});
