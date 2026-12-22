import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { crearContextoFrontend, crearElementoStub } from "./harness.mjs";

describe("core.js — i18n (t, TR, plural, TRP, STOR_CAT_TXT, RAIZ_TXT)", () => {
  it("traduce claves reales en es y al cambiar IDIOMA a en", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.evalExpr("IDIOMA"), "es");
    assert.equal(h.ctx.t("modo_normal"), "Normal");
    assert.equal(h.ctx.t("modo_avanzado"), "Avanzado");
    assert.equal(h.evalExpr('TR("escanear_discos")'), "Escanear todos los discos");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.t("modo_avanzado"), "Advanced");
    assert.equal(h.evalExpr('TR("escanear_discos")'), "Scan all drives");
  });

  it("sustituye placeholders {var} incluyendo múltiples ocurrencias", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(
      h.ctx.t("escaneo_progreso", { archivos: "1.500", bytes: "2.5 GB", actual: " — C:\\" }),
      "Escaneando… 1.500 archivos · 2.5 GB — C:\\"
    );
    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.t("cache_hace", { n: 12, u: "min" }), "12 min ago");

    // Múltiples ocurrencias del mismo placeholder
    h.i18n.es.__test_multi = "{x} + {x} = {y}";
    h.evalExpr('IDIOMA = "es"');
    assert.equal(h.ctx.t("__test_multi", { x: 2, y: 4 }), "2 + 2 = 4");
  });

  it("aplica fallback en cadena: en -> es -> nombre de clave", () => {
    const h = crearContextoFrontend(["core.js"]);
    h.i18n.es.__solo_en_es = "Texto solo en español";
    delete h.i18n.en.__solo_en_es;

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.t("__solo_en_es"), "Texto solo en español");
    assert.equal(h.ctx.t("__clave_inexistente_xyz"), "__clave_inexistente_xyz");
  });

  it("resuelve plural(s, n) y TRP(clave, n, vars) para n=1, n=0, n>1 y formato §1§", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.ctx.plural("archivo(s)", 1), "archivo");
    assert.equal(h.ctx.plural("archivo(s)", 0), "archivos");
    assert.equal(h.ctx.plural("archivo(s)", 5), "archivos");
    assert.equal(h.ctx.plural("opción(es)", 1), "opción");
    assert.equal(h.ctx.plural("opción(es)", 3), "opcións");

    // Clave real con (s) y variables
    assert.equal(h.ctx.TRP("puntos_disponibles_2", 1, { n: 1 }), " · 1 punto disponible");
    assert.equal(h.ctx.TRP("puntos_disponibles_2", 0, { n: 0 }), " · 0 puntos disponibles");
    assert.equal(h.ctx.TRP("puntos_disponibles_2", 4, { n: 4 }), " · 4 puntos disponibles");

    // Clave real con separador §1§
    assert.equal(h.ctx.TRP("archivo_s_recuperables", 1), " archivo (recuperable).");
    assert.equal(h.ctx.TRP("archivo_s_recuperables", 0), " archivos (recuperables).");
    assert.equal(h.ctx.TRP("archivo_s_recuperables", 7), " archivos (recuperables).");

    // Misma clave en EN (usa (s) en inglés)
    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.TRP("archivo_s_recuperables", 1), " file (recoverable).");
    assert.equal(h.ctx.TRP("archivo_s_recuperables", 3), " files (recoverable).");
  });

  it("traduce STOR_CAT_TXT y RAIZ_TXT en es/en y deja pasar valores no mapeados", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.ctx.STOR_CAT_TXT("Juegos"), "Juegos");
    assert.equal(h.ctx.RAIZ_TXT("Todos los discos"), "Todos los discos");
    assert.equal(h.ctx.STOR_CAT_TXT("Desconocida"), "Desconocida");
    assert.equal(h.ctx.RAIZ_TXT("D:\\Proyectos"), "D:\\Proyectos");
    assert.equal(h.ctx.RAIZ_TXT(null), "");
    assert.equal(h.ctx.RAIZ_TXT(undefined), "");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.STOR_CAT_TXT("Juegos"), "Games");
    assert.equal(h.ctx.RAIZ_TXT("Todos los discos"), "All drives");
    assert.equal(h.ctx.STOR_CAT_TXT("Desconocida"), "Desconocida");
    assert.equal(h.ctx.RAIZ_TXT("C:\\"), "C:\\");
  });
});

describe("core.js — Modo UI y preferencias (aplicarModoUi, aplicarI18nEstatico, aplicarPreferenciasUI)", () => {
  it("aplicarModoUi actualiza MODO_UI, body.classList y botones .modo-ui-op", () => {
    const btnNormal = crearElementoStub("button", { dataset: { modo: "normal" } });
    const btnAvanzado = crearElementoStub("button", {
      attributes: { "data-modo": "avanzado" },
    });
    const h = crearContextoFrontend(["core.js"], {
      querySelectorAll: { ".modo-ui-op": [btnNormal, btnAvanzado] },
    });

    h.ctx.aplicarModoUi("avanzado");
    assert.equal(h.evalExpr("MODO_UI"), "avanzado");
    assert.equal(h.document.body.classList.contains("modo-avanzado"), true);
    assert.equal(h.document.body.classList.contains("modo-normal"), false);
    assert.equal(btnAvanzado.classList.contains("activo"), true);
    assert.equal(btnNormal.classList.contains("activo"), false);

    h.ctx.aplicarModoUi("normal");
    assert.equal(h.evalExpr("MODO_UI"), "normal");
    assert.equal(h.document.body.classList.contains("modo-normal"), true);
    assert.equal(h.document.body.classList.contains("modo-avanzado"), false);
    assert.equal(btnNormal.classList.contains("activo"), true);
    assert.equal(btnAvanzado.classList.contains("activo"), false);
  });

  it("cambiar a modo normal desde TAB='carpetas' o TAB='red' vuelve a 'resumen' e invoca renderTabs()", () => {
    let llamadasRender = 0;
    const h = crearContextoFrontend(["core.js"], {
      globals: {
        renderTabs() {
          llamadasRender++;
        },
      },
    });

    h.evalExpr('TAB = "carpetas"');
    h.ctx.aplicarModoUi("normal");
    assert.equal(h.evalExpr("TAB"), "resumen");
    assert.equal(llamadasRender, 1);

    h.evalExpr('TAB = "red"');
    h.ctx.aplicarModoUi("normal");
    assert.equal(h.evalExpr("TAB"), "resumen");
    assert.equal(llamadasRender, 2);

    // En pestaña visible en modo normal (p. ej. "sistema") no redirige ni llama renderTabs
    h.evalExpr('TAB = "sistema"');
    h.ctx.aplicarModoUi("normal");
    assert.equal(h.evalExpr("TAB"), "sistema");
    assert.equal(llamadasRender, 2);
  });

  it("aplicarI18nEstatico actualiza lang y nodos data-i18n*", () => {
    const elTxt = crearElementoStub("span", { attributes: { "data-i18n": "tab_resumen" } });
    const elTitle = crearElementoStub("button", {
      attributes: { "data-i18n-title": "modo_normal_tip" },
    });
    const elPh = crearElementoStub("input", {
      attributes: { "data-i18n-placeholder": "ruta_carpeta_placeholder" },
    });
    const elAria = crearElementoStub("div", {
      attributes: { "data-i18n-aria": "modo_aria" },
    });

    const h = crearContextoFrontend(["core.js"], {
      querySelectorAll: {
        "[data-i18n]": [elTxt],
        "[data-i18n-title]": [elTitle],
        "[data-i18n-placeholder]": [elPh],
        "[data-i18n-aria]": [elAria],
      },
    });

    h.evalExpr('IDIOMA = "en"');
    h.ctx.aplicarI18nEstatico();

    assert.equal(h.document.documentElement.lang, "en");
    assert.equal(elTxt.textContent, h.i18n.en.tab_resumen);
    assert.equal(elTitle.title, h.i18n.en.modo_normal_tip);
    assert.equal(elPh.placeholder, h.i18n.en.ruta_carpeta_placeholder);
    assert.equal(elAria.getAttribute("aria-label"), h.i18n.en.modo_aria);
  });

  it("aplicarPreferenciasUI aplica idioma, clases de body, modo UI y sincroniza controles", () => {
    const opEs = crearElementoStub("button", { attributes: { "data-idioma": "es" } });
    const opEn = crearElementoStub("button", { attributes: { "data-idioma": "en" } });
    const posArr = crearElementoStub("button", { attributes: { "data-posicion": "arriba" } });
    const posIzq = crearElementoStub("button", { attributes: { "data-posicion": "izquierda" } });
    const chkTransp = crearElementoStub("input");
    const chkAuto = crearElementoStub("input");
    const chkBand1 = crearElementoStub("input");
    const chkBand2 = crearElementoStub("input");

    const h = crearContextoFrontend(["core.js"], {
      querySelectorAll: {
        "#segIdioma .popover-op": [opEs, opEn],
        "#segPosicion .popover-op": [posArr, posIzq],
        'input[id="chkMinimizarBandeja"]': [chkBand1, chkBand2],
      },
      elementosById: {
        chkTransparencia: chkTransp,
        chkAutoEscanear: chkAuto,
      },
    });

    h.evalExpr(`
      PREFS.idioma = "en";
      PREFS.posicion_pestanas = "izquierda";
      PREFS.transparencia = false;
      PREFS.modo_ui = "avanzado";
      PREFS.auto_escanear = false;
      PREFS.minimizar_a_bandeja = true;
    `);
    h.ctx.aplicarPreferenciasUI();

    assert.equal(h.evalExpr("IDIOMA"), "en");
    assert.equal(h.document.documentElement.lang, "en");
    assert.equal(h.document.body.classList.contains("nav-izquierda"), true);
    assert.equal(h.document.body.classList.contains("sin-transparencia"), true);
    assert.equal(h.document.body.classList.contains("modo-avanzado"), true);
    assert.equal(opEn.classList.contains("activo"), true);
    assert.equal(opEs.classList.contains("activo"), false);
    assert.equal(posIzq.classList.contains("activo"), true);
    assert.equal(posArr.classList.contains("activo"), false);
    assert.equal(chkTransp.checked, false);
    assert.equal(chkAuto.checked, false);
    assert.equal(chkBand1.checked, true);
    assert.equal(chkBand2.checked, true);
  });
});

describe("core.js — Formato y sanitización", () => {
  it("esc(v) escapa &, <, >, \", ' y maneja null/undefined/números", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(
      h.ctx.esc(`<img src="x" onerror='alert(1)&2'>`),
      "&lt;img src=&quot;x&quot; onerror=&#39;alert(1)&amp;2&#39;&gt;"
    );
    assert.equal(h.ctx.esc(null), "");
    assert.equal(h.ctx.esc(undefined), "");
    assert.equal(h.ctx.esc(42), "42");
    assert.equal(h.ctx.esc(0), "0");
  });

  it("fmtBytes formatea 0, B, KB, MB, GB, TB, negativos y no numéricos", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.ctx.fmtBytes(0), "0 B");
    assert.equal(h.ctx.fmtBytes(512), "512 B");
    assert.equal(h.ctx.fmtBytes(1024), "1.0 KB");
    assert.equal(h.ctx.fmtBytes(1536), "1.5 KB");
    assert.equal(h.ctx.fmtBytes(1024 ** 2 * 2.5), "2.5 MB");
    assert.equal(h.ctx.fmtBytes(1024 ** 3 * 3), "3.0 GB");
    assert.equal(h.ctx.fmtBytes(1024 ** 4 * 1.25), "1.3 TB");
    assert.equal(h.ctx.fmtBytes(-2048), "-2.0 KB");
    assert.equal(h.ctx.fmtBytes("no-num"), "0 B");
    assert.equal(h.ctx.fmtBytes(null), "0 B");
    assert.equal(h.ctx.fmtBytes(undefined), "0 B");
  });

  it("fmtRuta normaliza 'C:' -> 'C:\\\\', preserva rutas completas y maneja null/undefined", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.ctx.fmtRuta("C:"), "C:\\");
    assert.equal(h.ctx.fmtRuta("d:"), "d:\\");
    assert.equal(h.ctx.fmtRuta("C:\\"), "C:\\");
    assert.equal(h.ctx.fmtRuta("C:\\Users\\Demo\\file.txt"), "C:\\Users\\Demo\\file.txt");
    assert.equal(h.ctx.fmtRuta(null), "");
    assert.equal(h.ctx.fmtRuta(undefined), "");
  });

  it("fmtMmSs formatea null, NaN, negativos, 0, 65 y 3600", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.ctx.fmtMmSs(null), "—");
    assert.equal(h.ctx.fmtMmSs(undefined), "—");
    assert.equal(h.ctx.fmtMmSs(Number.NaN), "—");
    assert.equal(h.ctx.fmtMmSs("abc"), "—");
    assert.equal(h.ctx.fmtMmSs(-10), "00:00");
    assert.equal(h.ctx.fmtMmSs(0), "00:00");
    assert.equal(h.ctx.fmtMmSs(65), "01:05");
    assert.equal(h.ctx.fmtMmSs(3600), "60:00");
  });

  it("_numValido, fmtSmartVal, fmtEntero, fmtHoras y fmtTb tratan 0 como válido y rechazan inválidos con '—'", () => {
    const h = crearContextoFrontend(["core.js"]);
    const invalidos = ["", "   ", null, undefined, true, false, Number.NaN, Infinity, -Infinity, "abc"];

    for (const v of invalidos) {
      assert.equal(h.ctx._numValido(v), false, `_numValido(${String(v)}) debe ser false`);
      assert.equal(h.ctx.fmtSmartVal(v, " °C"), "—");
      assert.equal(h.ctx.fmtEntero(v), "—");
      assert.equal(h.ctx.fmtHoras(v), "—");
      assert.equal(h.ctx.fmtTb(v), "—");
    }

    assert.equal(h.ctx._numValido(0), true);
    assert.equal(h.ctx._numValido("0"), true);
    assert.equal(h.ctx._numValido(" 42.5 "), true);

    assert.equal(h.ctx.fmtSmartVal(0, " °C"), "0 °C");
    assert.equal(h.ctx.fmtSmartVal(42, " °C"), "42 °C");
    assert.equal(h.ctx.fmtSmartVal(42.34, "%"), "42.3%");

    assert.equal(h.ctx.fmtEntero(0), "0");
    assert.equal(h.ctx.fmtEntero(1531.6), h.ctx.fmtNum(1532));

    assert.equal(h.ctx.fmtHoras(0), "0 h");
    assert.equal(h.ctx.fmtHoras(1200), h.ctx.fmtNum(1200) + " h");

    assert.equal(h.ctx.fmtTb(0), "0.0 TB");
    assert.equal(h.ctx.fmtTb(12.34), "12.3 TB");
  });

  it("LOC_IDIOMA() y fmtNum() respetan IDIOMA con separador de miles siempre activo", () => {
    const h = crearContextoFrontend(["core.js"]);
    assert.equal(h.ctx.LOC_IDIOMA(), "es-ES");
    assert.equal(
      h.ctx.fmtNum(1531),
      Number(1531).toLocaleString("es-ES", { useGrouping: "always" })
    );
    assert.equal(h.ctx.fmtNum(1531), "1.531");
    assert.equal(h.ctx.fmtNum(1234567), "1.234.567");

    h.evalExpr('IDIOMA = "en"');
    assert.equal(h.ctx.LOC_IDIOMA(), "en-US");
    assert.equal(
      h.ctx.fmtNum(1531),
      Number(1531).toLocaleString("en-US", { useGrouping: "always" })
    );
    assert.equal(h.ctx.fmtNum(1531), "1,531");
    assert.equal(h.ctx.fmtNum(1234567), "1,234,567");
  });
});

describe("core.js — Errores de backend (traducirBackend, mensajeError403)", () => {
  it("traducirBackend traduce código existente vía be_<codigo> con params y cae a fallback si falta o no existe", () => {
    const h = crearContextoFrontend(["core.js"]);

    assert.equal(
      h.ctx.traducirBackend({ codigo: "accion_desconocida", params: { accion: "foo" } }, "fallback"),
      "Acción desconocida: foo"
    );

    assert.equal(
      h.ctx.traducirBackend({ codigo: "uac_cancelado" }, "fallback"),
      h.i18n.es.be_uac_cancelado
    );

    h.evalExpr('IDIOMA = "en"');
    assert.equal(
      h.ctx.traducirBackend({ codigo: "accion_desconocida", params: { accion: "foo" } }, "fallback"),
      "Unknown action: foo"
    );
    assert.equal(
      h.ctx.traducirBackend({ codigo: "uac_cancelado" }, "fallback"),
      h.i18n.en.be_uac_cancelado
    );

    assert.equal(
      h.ctx.traducirBackend({ codigo: "codigo_que_no_existe_en_i18n" }, "Mensaje original"),
      "Mensaje original"
    );
    assert.equal(h.ctx.traducirBackend({}, "Mensaje sin código"), "Mensaje sin código");
    assert.equal(h.ctx.traducirBackend(null, "Fallback nulo"), "Fallback nulo");
  });

  it("mensajeError403 distingue requiere_admin, origen_bloqueado, token_invalido y 403 genérico", () => {
    const h = crearContextoFrontend(["core.js"]);

    assert.equal(
      h.ctx.mensajeError403({ message: "necesita UAC", datos: { codigo: "requiere_admin" } }),
      h.i18n.es.err403_admin_pfx + "necesita UAC"
    );
    assert.equal(
      h.ctx.mensajeError403({ message: "Origin inválido", datos: { codigo: "origen_bloqueado" } }),
      h.i18n.es.err403_origen_pfx + "Origin inválido"
    );
    assert.equal(
      h.ctx.mensajeError403({ message: "ignored", datos: { codigo: "token_invalido" } }),
      h.i18n.es.err403_token
    );
    assert.equal(
      h.ctx.mensajeError403({ message: "Acceso denegado" }),
      h.i18n.es.err403_sin_admin_pfx + "Acceso denegado"
    );

    h.evalExpr('IDIOMA = "en"');
    assert.equal(
      h.ctx.mensajeError403({ message: "needs UAC", datos: { codigo: "requiere_admin" } }),
      h.i18n.en.err403_admin_pfx + "needs UAC"
    );
    assert.equal(
      h.ctx.mensajeError403({ message: "bad token", datos: { codigo: "token_invalido" } }),
      h.i18n.en.err403_token
    );
  });
});
