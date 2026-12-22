"use strict";
// DSTForge — almacenamiento, Resumen, Apps, Carpetas y Limpieza.
// ---- Herramientas de gestión de almacenamiento ------------------------------
// PESADOS: buscador de archivos pesados (carpeta, tamaño mínimo, categoría)
//   con sondeo en segundo plano (timer).
// DUPS: análisis de duplicados; DUPS.sel guarda las rutas marcadas para enviar
//   a la Papelera con la regla de oro «conservar al menos una copia por grupo».
// RESTOS: restos tras desinstalar una aplicación (AppData/ProgramData).
const PESADOS={ruta:"",minMB:"500",custom:"",categoria:"todo",estado:null,timer:null};
const DUPS={ruta:"",estado:null,timer:null,sel:new Set(),msg:null};
const RESTOS={nombre:null,cargando:false,items:null,sel:new Set(),msg:null};

function renderResumen(res){
  const recuperable=(res.recomendaciones||[]).filter(r=>r.nivel==="VACIAR"&&!LIMPIADO.has(r.indice)).reduce((a,r)=>a+r.bytes,0);
  const m=document.createElement("div"); m.className="metricas";
  for(const [etiqueta,valor] of [[t("metric_total"),fmtBytes(res.total_bytes)],[t("metric_archivos"),fmtNum(res.total_archivos)],[t("metric_tiempo"),(Number(res.segundos)||0).toFixed(1)+" s"],[t("metric_recuperable"),fmtBytes(recuperable)]]){
    const c=document.createElement("div"); c.className="metrica";
    const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
    const e=document.createElement("div"); e.className="etiqueta"; e.textContent=etiqueta;
    c.appendChild(v); c.appendChild(e); m.appendChild(c);
  }
  $("contenido").appendChild(m);
  renderComparativa(res);
  renderDiscos(res); renderHistorial(); renderSecciones(res);
  if(SMART_RESUMEN===null&&!SMART_CARGANDO)cargarSmartResumen();
  if(INST_DATA===null&&!INST_CARGANDO)cargarInstantaneas();
  renderInstantaneas();
}
// ---- v2.2 lote 8: instantáneas «Antes / Después» (Resumen) ------------------
// Captura local (dstforge_snapshots.json): espacio libre en discos, RAM en
// reposo e inicios activos. Mismo patrón ligero que SMART_RESUMEN: carga
// asíncrona que NO bloquea el render inicial y repinta con renderTabs().
// INST_DATA: {instantaneas:[...], comparativa:{...}|null} o null (sin cargar).
var INST_DATA=null;
var INST_CARGANDO=false;
var INST_ERROR="";
// Verdadero mientras corre instAccion (POST en curso): los botones de la
// tarjeta se pintan deshabilitados para evitar el doble clic.
var INST_OCUPADO=false;
// Selección manual Antes/Después por índice de la lista (null = por defecto
// penúltima [1] vs última [0], igual que el backend).
var INST_SEL=null;
async function cargarInstantaneas(){
  if(INST_CARGANDO||INST_DATA!==null)return;
  INST_CARGANDO=true;
  try{
    const r=await apiGet("/api/instantaneas",30000);
    INST_DATA=(r&&r.ok)?{instantaneas:Array.isArray(r.instantaneas)?r.instantaneas:[],comparativa:r.comparativa||null}:{instantaneas:[],comparativa:null};
  }catch(e){ INST_DATA={instantaneas:[],comparativa:null}; }
  finally{ INST_CARGANDO=false; }
  if(TAB==="resumen"){ try{ renderTabs(); }catch(e){ /* tolerante a stubs */ } }
}
// Comparativa cliente (espejo exacto de instantaneas::calcular_comparativa).
function compInstantaneas(antes,despues){
  return {
    espacio:Number(despues.disco_libre_bytes||0)-Number(antes.disco_libre_bytes||0),
    ram:Number(antes.ram_usada_bytes||0)-Number(despues.ram_usada_bytes||0),
    ramPct:Number(despues.ram_porcentaje||0)-Number(antes.ram_porcentaje||0),
    inicios:Number(despues.inicio_activos||0)-Number(antes.inicio_activos||0)
  };
}
function fmtSignedBytes(d){ const s=d>0?"+":(d<0?"\u2212":"\u00b1"); return s+fmtBytes(Math.abs(Number(d)||0)); }
function fmtSignedInt(d){ const n=Number(d)||0; return (n>0?"+":(n<0?"\u2212":"\u00b1"))+Math.abs(n); }
function etiquetaInstantanea(inst){
  const base=String(inst&&inst.fecha?inst.fecha:"?");
  const et=inst&&inst.etiqueta?String(inst.etiqueta).trim():"";
  return et?base+" — "+et:base;
}
async function instAccion(fn){
  INST_OCUPADO=true;
  try{
    await fn();
    INST_ERROR="";
  }catch(e){ INST_ERROR=String(e&&e.message?e.message:e); }
  try{ const r=await apiGet("/api/instantaneas",30000);
    INST_DATA=(r&&r.ok)?{instantaneas:Array.isArray(r.instantaneas)?r.instantaneas:[],comparativa:r.comparativa||null}:INST_DATA;
  }catch(e){ /* se conserva lo último válido */ }
  INST_SEL=null;
  INST_OCUPADO=false;
  if(TAB==="resumen"){ try{ renderTabs(); }catch(e){} }
}
// Fila de acciones común (con >= 1 instantánea guardada): «Guardar
// instantánea» + «Limpiar». Deshabilitados mientras corre instAccion
// (evita el doble clic sobre un POST en curso).
function filaAccionesInstantaneas(){
  const fila=document.createElement("div"); fila.className="inst-acciones";
  const btnG=document.createElement("button"); btnG.className="btn primario btn-mini"; btnG.textContent=TR("inst_guardar");
  btnG.addEventListener("click",guardarInstantanea);
  const btnL=document.createElement("button"); btnL.className="btn btn-mini peligro"; btnL.textContent=TR("inst_limpiar");
  btnL.addEventListener("click",limpiarInstantaneas);
  if(INST_OCUPADO){ btnG.disabled=true; btnL.disabled=true; }
  fila.appendChild(btnG); fila.appendChild(btnL);
  return fila;
}
function guardarInstantanea(){ return instAccion(async()=>{ await api("/api/instantaneas",{}); }); }
function limpiarInstantaneas(){
  if(!window.confirm(TR("inst_confirmar_limpiar")))return;
  return instAccion(async()=>{ await api("/api/instantaneas/limpiar",{}); });
}
// Construye el cuerpo de la tarjeta según el número de instantáneas:
// 0 → explicación + botón; 1 → línea base + invitación; >=2 → 3 deltas con
// selectores Antes/Después, historial compacto y botón Limpiar.
function renderInstantaneas(){
  const t=tarjeta(TR("inst_titulo"),TR("inst_subtitulo"));
  t.classList.add("inst-card");
  const datos=INST_DATA;
  if(datos===null){
    const carg=document.createElement("div"); carg.className="inst-cargando"; carg.textContent="\u2026";
    t.appendChild(carg);
    $("contenido").appendChild(t);
    return;
  }
  const lista=datos.instantaneas||[];
  if(INST_ERROR){
    const err=document.createElement("div"); err.className="inst-error"; err.textContent=INST_ERROR;
    t.appendChild(err);
  }
  if(!lista.length){
    const vacio=document.createElement("div"); vacio.className="inst-estado"; vacio.textContent=TR("inst_vacio");
    t.appendChild(vacio);
    const btn=document.createElement("button"); btn.className="btn primario btn-mini"; btn.textContent=TR("inst_guardar");
    btn.addEventListener("click",guardarInstantanea);
    t.appendChild(btn);
    $("contenido").appendChild(t);
    return;
  }
  if(lista.length===1){
    const base=document.createElement("div"); base.className="inst-linea-base"; base.textContent=TR("inst_linea_base");
    t.appendChild(base);
    const u=lista[0];
    for(const [lab,val] of [[TR("inst_lbl_libre"),fmtBytes(u.disco_libre_bytes)],[TR("inst_lbl_ram"),fmtBytes(u.ram_usada_bytes)+" ("+fmtEntero(u.ram_porcentaje)+"%)"],[TR("inst_lbl_inicios"),fmtEntero(u.inicio_activos)+" / "+fmtEntero(u.inicio_total)]]){
      const fila=document.createElement("div"); fila.className="inst-fila";
      const l=document.createElement("span"); l.className="inst-fila-lab"; l.textContent=lab;
      const v=document.createElement("span"); v.className="inst-fila-val"; v.textContent=val;
      fila.appendChild(l); fila.appendChild(v); t.appendChild(fila);
    }
    const fecha=document.createElement("div"); fecha.className="inst-fecha"; fecha.textContent=etiquetaInstantanea(u);
    t.insertBefore(fecha,base.nextSibling);
    const invita=document.createElement("div"); invita.className="inst-estado"; invita.textContent=TR("inst_invita");
    t.appendChild(invita);
    t.appendChild(filaAccionesInstantaneas());
    $("contenido").appendChild(t);
    return;
  }
  // >= 2 instantáneas: deltas destacados + selectores + historial.
  const sel=INST_SEL||{antes:Math.min(1,lista.length-1),despues:0};
  const comp=compInstantaneas(lista[sel.antes]||lista[1],lista[sel.despues]||lista[0]);
  const selRow=document.createElement("div"); selRow.className="inst-selects";
  function mkSel(label,idx,other,onChange){
    const wrap=document.createElement("label"); wrap.className="inst-sel";
    const lab=document.createElement("span"); lab.textContent=label; wrap.appendChild(lab);
    const s=document.createElement("select");
    lista.forEach((inst,i)=>{ const o=document.createElement("option"); o.value=String(i); o.textContent=etiquetaInstantanea(inst); if(i===idx)o.selected=true; s.appendChild(o); });
    s.addEventListener("change",()=>{ onChange(Number(s.value)); });
    wrap.appendChild(s);
    return wrap;
  }
  selRow.appendChild(mkSel(TR("inst_antes"),sel.antes,sel.despues,v=>{ INST_SEL={antes:v,despues:sel.despues}; renderTabs(); }));
  selRow.appendChild(mkSel(TR("inst_despues"),sel.despues,sel.antes,v=>{ INST_SEL={antes:sel.antes,despues:v}; renderTabs(); }));
  t.appendChild(selRow);
  const metas=document.createElement("div"); metas.className="metricas inst-metas";
  // Cada métrica tiene su dirección de "mejora": espacio y RAM liberada
  // positivos mejoran; inicios negativos mejoran; el % de RAM se muestra
  // informativo (delta del dwMemoryLoad).
  const tiles=[
    {etiq:TR("inst_delta_espacio"),txt:fmtSignedBytes(comp.espacio),cls:comp.espacio>0?"inst-mejora":(comp.espacio<0?"inst-peor":"inst-neutro")},
    {etiq:TR("inst_delta_ram"),txt:fmtSignedBytes(comp.ram)+" ("+fmtSignedInt(comp.ramPct)+" %)",cls:comp.ram>0?"inst-mejora":(comp.ram<0?"inst-peor":"inst-neutro")},
    {etiq:TR("inst_delta_inicios"),txt:fmtSignedInt(comp.inicios),cls:comp.inicios<0?"inst-mejora":(comp.inicios>0?"inst-peor":"inst-neutro")}
  ];
  for(const tile of tiles){
    const c=document.createElement("div"); c.className="metrica "+tile.cls;
    const v=document.createElement("div"); v.className="valor"; v.textContent=tile.txt;
    const e=document.createElement("div"); e.className="etiqueta"; e.textContent=tile.etiq;
    c.appendChild(v); c.appendChild(e); metas.appendChild(c);
  }
  t.appendChild(metas);
  const hist=document.createElement("div"); hist.className="inst-historial";
  lista.forEach((inst,i)=>{
    const fila=document.createElement("div"); fila.className="inst-hist-fila";
    if(i===sel.antes||i===sel.despues){
      const tag=document.createElement("span"); tag.className="inst-hist-tag"; tag.textContent=(i===sel.antes)?TR("inst_antes"):TR("inst_despues");
      fila.appendChild(tag);
    }
    const txt=document.createElement("span"); txt.textContent=etiquetaInstantanea(inst);
    fila.appendChild(txt);
    hist.appendChild(fila);
  });
  t.appendChild(hist);
  t.appendChild(filaAccionesInstantaneas());
  $("contenido").appendChild(t);
}
function renderComparativa(res){
  // Comparativa contra el escaneo completo anterior (solo si existe historial).
  const ant=res.historial_anterior;
  if(!ant||!ant.categorias)return;
  const t=tarjeta(TR("comparativa_con_el_escaneo_anterior"),TR("escaneo_completo_del")+(ant.fecha||"?"));
  const difTotal=(Number(res.total_bytes)||0)-(Number(ant.total_bytes)||0);
  const linea=document.createElement("div"); linea.className="comparativa-linea";
  const signo=difTotal>=0?"+":"\u2212";
  linea.textContent=TR("metric_total")+": "+signo+fmtBytes(Math.abs(difTotal))+" "+(difTotal>=0?TR("mas"):TR("menos"))+" "+TR("que_escaneo_anterior");
  t.appendChild(linea);
  // Categoría que más subió o bajó (mayor cambio absoluto).
  let cat=null,mayor=-1;
  for(const nom of Object.keys(ant.categorias||{})){
    const d=(res.datos&&res.datos[nom]?res.datos[nom].bytes:0)-(ant.categorias[nom]||0);
    if(Math.abs(d)>mayor){mayor=Math.abs(d);cat={nom,d};}
  }
  for(const nom of Object.keys(res.datos||{})){
    if(ant.categorias&&!(nom in ant.categorias))continue;
    if(ant.categorias&&nom in ant.categorias)continue;
    const d=res.datos[nom].bytes;
    if(d>mayor){mayor=d;cat={nom,d};}
  }
  if(cat&&cat.nom&&mayor>0){
    const sub=cat.d>=0;
    const det=document.createElement("div"); det.className="comparativa-det";
    det.textContent=(sub?TR("la_categoria_que_mas_subio_fue"):TR("la_categoria_que_mas_bajo_fue"))+STOR_CAT_TXT(cat.nom)+" ("+(sub?"+":"\u2212")+fmtBytes(Math.abs(cat.d))+").";
    t.appendChild(det);
  }
  $("contenido").appendChild(t);
}
// ---- Caché ligera S.M.A.R.T. para el Resumen (v1.5.0) ----------------------
// Cruza las letras montadas (d.letras) de GET /api/sistema/discos con cada
// unidad lógica de renderDiscos(res). Es totalmente tolerante a stubs vacíos
// ({ok:true} sin discos) para no lanzar ni provocar re-renderizados espurios.
var SMART_RESUMEN=null;
var SMART_CARGANDO=false;
async function cargarSmartResumen(){
  if(SMART_CARGANDO||SMART_RESUMEN!==null)return;
  SMART_CARGANDO=true;
  try{
    const r=await apiGet("/api/sistema/discos",30000);
    if(r&&r.ok&&Array.isArray(r.discos)){
      SMART_RESUMEN=r.discos;
      if(!SISTEMA.discos)SISTEMA.discos=r;
      if(SMART_RESUMEN.length&&TAB==="resumen"&&RES){
        try{ renderTabs(); }catch(e){ /* tolerante a stubs */ }
      }
    }else{
      SMART_RESUMEN=[];
    }
  }catch(e){ SMART_RESUMEN=[]; }
  finally{ SMART_CARGANDO=false; }
}
function buscarDiscoSmartPorLetra(letra){
  const norm=String(letra||"").trim().toUpperCase().slice(0,2);
  if(!/^[A-Z]:$/.test(norm))return null;
  const lista=Array.isArray(SMART_RESUMEN)?SMART_RESUMEN:((SISTEMA&&SISTEMA.discos&&Array.isArray(SISTEMA.discos.discos))?SISTEMA.discos.discos:[]);
  for(const sd of lista){
    if(!sd||!Array.isArray(sd.letras))continue;
    for(const l of sd.letras){
      if(String(l||"").trim().toUpperCase().slice(0,2)===norm)return sd;
    }
  }
  return null;
}
function estadoSemaforoSmart(sd){
  const salud=String((sd&&sd.salud)||"").trim().toLowerCase();
  const crit=_numValido(sd&&sd.critical_warning)&&Number(sd.critical_warning)>0;
  const errMed=_numValido(sd&&sd.errores_medios)&&Number(sd.errores_medios)>0;
  const temp=_numValido(sd&&sd.temperatura_c)?Number(sd.temperatura_c):null;
  const desg=_numValido(sd&&sd.desgaste_pct)?Number(sd.desgaste_pct):null;
  if(crit||errMed||salud==="unhealthy"||(temp!==null&&temp>=75)||(desg!==null&&desg>=95)){
    return {cls:"err",etiqueta:TR("critico")};
  }
  if(salud==="warning"||(temp!==null&&temp>=65)||(desg!==null&&desg>=80)){
    return {cls:"warn",etiqueta:TR("smart_alerta")};
  }
  return {cls:"ok",etiqueta:salud==="healthy"?TR("salud_healthy"):(sd&&sd.salud?String(sd.salud):"OK")};
}
function construirPildoraSmartResumen(sd){
  const fila=document.createElement("div"); fila.className="smart-resumen-fila";
  const sem=estadoSemaforoSmart(sd);
  const badge=document.createElement("span");
  badge.className="smart-resumen-pill smart-resumen-"+sem.cls;
  const punto=document.createElement("span"); punto.className="smart-resumen-dot";
  const lbl=document.createElement("span"); lbl.textContent="S.M.A.R.T. "+sem.etiqueta;
  badge.appendChild(punto); badge.appendChild(lbl);
  fila.appendChild(badge);
  const partes=[];
  if(_numValido(sd.temperatura_c))partes.push(fmtSmartVal(sd.temperatura_c," \u00b0C"));
  if(_numValido(sd.vida_util_pct))partes.push(TR("vida_util_2")+fmtSmartVal(sd.vida_util_pct,"%"));
  else if(_numValido(sd.desgaste_pct))partes.push(TR("desgaste_2")+fmtSmartVal(sd.desgaste_pct,"%"));
  if(_numValido(sd.tbw_tb))partes.push("TBW "+fmtTb(sd.tbw_tb));
  if(sd.modelo)partes.push(String(sd.modelo));
  if(partes.length){
    const meta=document.createElement("span"); meta.className="smart-resumen-meta";
    meta.textContent=partes.join(" \u00b7 ");
    meta.title=partes.join(" \u00b7 "); // texto completo al pasar el ratón
    fila.appendChild(meta);
  }
  return fila;
}
function renderDiscos(res){
  const t=tarjeta(TR("discos"),TR("uso_actual_de_cada_unidad_fija_escaneo")+fmtRuta(RAIZ_TXT(res.raiz)));
  const g=document.createElement("div"); g.className="discos-grid";
  for(const d of res.discos){
    const pct=d.total?d.usado/d.total*100:0;
    const div=document.createElement("div"); div.className="disco";
    const cab=document.createElement("div"); cab.className="disco-cab";
    const l=document.createElement("span"); l.textContent=fmtRuta(d.letra);
    const p=document.createElement("span"); p.textContent=pct.toFixed(0)+TR("usado");
    cab.appendChild(l); cab.appendChild(p);
    const bar=document.createElement("div"); bar.className="disco-barra";
    const relleno=document.createElement("div"); relleno.className="disco-relleno";
    relleno.style.width=Math.min(100,pct)+"%";
    relleno.style.background=pct>90?"#ff453a":pct>75?"#ff9f0a":"#30d158";
    bar.appendChild(relleno);
    const txt=document.createElement("div"); txt.className="disco-txt";
    txt.textContent=fmtBytes(d.usado)+TR("disk_usados_sep")+fmtBytes(d.libre)+TR("disk_libres_de")+fmtBytes(d.total);
    div.appendChild(cab); div.appendChild(bar); div.appendChild(txt);
    const sd=buscarDiscoSmartPorLetra(d.letra);
    if(sd)div.appendChild(construirPildoraSmartResumen(sd));
    g.appendChild(div);
  }
  t.appendChild(g); $("contenido").appendChild(t);
}
function renderSecciones(res){
  const secciones=Object.entries(res.datos).filter(([k,v])=>v.bytes>0)
    .sort((a,b)=>b[1].bytes-a[1].bytes);
  if(!secciones.length) return;
  // v2.0.x: los escaneos de UNIDAD incluyen «Espacio disponible» (suma de
  // libre de res.discos) como segmento/ fila propia; los escaneos de una
  // sola carpeta no lo muestran. En escaneos de unidad los anchos y % se
  // recalculan sobre (suma de secciones + espacio disponible).
  const esDisco=Array.isArray(res.discos)&&res.discos.length>0;
  let libre=0;
  if(esDisco){ for(const d of res.discos) libre+=Number(d.libre)||0; }
  const totalSecc=secciones.reduce((s,[,v])=>s+(v.bytes||0),0);
  const total=esDisco?((totalSecc+libre)||1):(res.total_bytes||1);
  const t=tarjeta(TR("secciones"),TR("distribucion_del_almacenamiento_por_tipo_de_cont"));
  const apilada=document.createElement("div"); apilada.className="apilada";
  for(const [nom,info] of secciones){
    const s=document.createElement("div"); s.className="seg";
    s.style.width=(info.bytes/total*100)+"%";
    s.style.background=COLORES[nom]||"#636366";
    s.title=STOR_CAT_TXT(nom)+": "+fmtBytes(info.bytes);
    apilada.appendChild(s);
  }
  if(esDisco&&libre>0){
    const s=document.createElement("div"); s.className="seg seg-libre";
    s.style.width=(libre/total*100)+"%";
    s.title=TR("espacio_disponible")+": "+fmtBytes(libre);
    apilada.appendChild(s);
  }
  t.appendChild(apilada);
  const tabla=document.createElement("div"); tabla.className="tabla-leyenda";
  for(const c of [TR("seccion"),TR("tamano"),TR("archivos"),"%"]){
    const h=document.createElement("div"); h.textContent=c;
    if(c===TR("seccion")){h.style.textAlign="left";}else{h.classList.add("num");}
    tabla.appendChild(h);
  }
  for(const [nom,info] of secciones){
    const filaNom=document.createElement("div"); filaNom.className="ley-nom";
    const mk=document.createElement("span"); mk.className="muestra"; mk.style.background=COLORES[nom]||"#636366";
    const tx=document.createElement("span"); tx.textContent=STOR_CAT_TXT(nom);
    filaNom.appendChild(mk); filaNom.appendChild(tx); tabla.appendChild(filaNom);
    const b=document.createElement("div"); b.className="num"; b.textContent=fmtBytes(info.bytes); tabla.appendChild(b);
    const a=document.createElement("div"); a.className="num"; a.textContent=fmtNum(info.archivos); tabla.appendChild(a);
    const p=document.createElement("div"); p.className="num pct"; p.textContent=(info.bytes/total*100).toFixed(1)+"%"; tabla.appendChild(p);
  }
  if(esDisco&&libre>0){
    // Fila «Espacio disponible»: muestra con borde ligero discontinuo (CSS
    // .muestra-libre), tamaño formateado, «—» en Archivos y su %.
    const filaNom=document.createElement("div"); filaNom.className="ley-nom";
    const mk=document.createElement("span"); mk.className="muestra muestra-libre";
    const tx=document.createElement("span"); tx.textContent=TR("espacio_disponible");
    filaNom.appendChild(mk); filaNom.appendChild(tx); tabla.appendChild(filaNom);
    const b=document.createElement("div"); b.className="num"; b.textContent=fmtBytes(libre); tabla.appendChild(b);
    const a=document.createElement("div"); a.className="num"; a.textContent="\u2014"; tabla.appendChild(a);
    const p=document.createElement("div"); p.className="num pct"; p.textContent=(libre/total*100).toFixed(1)+"%"; tabla.appendChild(p);
  }
  t.appendChild(tabla); $("contenido").appendChild(t);
}

// ---- Gráfica histórica del almacenamiento (SVG puro, v1.1) -----------------
// Evolución temporal del espacio usado (GB) por unidad, leída de
// dstforge_history.json vía GET /api/historial. Cero librerías externas: SVG
// construido a mano con viewBox responsivo, leyenda por unidad y <title>
// nativos en cada punto (fecha y GB exactos al pasar el cursor).
// Casos límite: 0 registros -> estado discreto; 1 registro -> punto inicial
// + nota breve; 2+ registros -> polilíneas por unidad.
const HIST={datos:null,cargando:false};
const HIST_COLORES=["#0a84ff","#30d158","#ff9f0a","#bf5af2","#64d2ff","#ff375f","#ffd60a","#aeaeb2"];
const HIST_NS="http://www.w3.org/2000/svg";
async function cargarHistorial(){
  if(HIST.cargando||HIST.datos)return; // carga única por sesión
  HIST.cargando=true;
  try{
    const r=await apiGet("/api/historial",20000);
    HIST.datos=(r&&Array.isArray(r.historial))?r.historial:[];
  }catch(e){ HIST.datos=[]; } // error de red: estado vacío, la tarjeta no se congela
  finally{ HIST.cargando=false; }
}
// "YYYY-MM-DD HH:MM:SS" -> "dd/MM/yy" (etiqueta del eje X).
function histFechaCorta(fecha){
  const m=/^(\d{4})-(\d{2})-(\d{2})/.exec(String(fecha||""));
  if(!m)return String(fecha||"");
  return m[3]+"/"+m[2]+"/"+m[1].slice(2);
}
// Etiqueta del eje Y: entero a partir de 10 GB, 1 decimal por debajo.
function histEtiquetaGB(gb){ return gb>=10?gb.toFixed(0):gb.toFixed(1); }
function construirGraficoHistorial(historial){
  const cont=document.createElement("div"); cont.className="hist-cont";
  // El historial se guarda con lo más reciente primero: se invierte para
  // obtener el orden cronológico (izquierda = más antiguo).
  const regs=(Array.isArray(historial)?historial:[]).slice().reverse();
  if(!regs.length){
    const p=document.createElement("div"); p.className="subtitulo";
    p.style.marginBottom="0";
    p.textContent=TR("el_historial_aparecera_aqui_tras_el_primer_escan");
    cont.appendChild(p);
    return cont;
  }
  // Series por unidad: puntos {indice, fecha, gb} en orden cronológico.
  const unidades=[]; const porUnidad={};
  regs.forEach((reg,i)=>{
    for(const d of (reg.discos||[])){
      const letra=String(d.letra||"");
      if(!letra)continue;
      if(!(letra in porUnidad)){ porUnidad[letra]=[]; unidades.push(letra); }
      porUnidad[letra].push({indice:i, fecha:reg.fecha||"", gb:(Number(d.usado)||0)/1073741824});
    }
  });
  // Escala Y: máximo con margen; si todo vale 0, un eje de 1 GB.
  let maxY=0;
  for(const l of unidades)for(const p of porUnidad[l])if(p.gb>maxY)maxY=p.gb;
  if(maxY<=0)maxY=1;
  maxY*=1.15;
  const W=640,H=260,ML=52,MR=14,MT=14,MB=30;
  const svg=document.createElementNS(HIST_NS,"svg");
  svg.setAttribute("viewBox","0 0 "+W+" "+H);
  svg.setAttribute("class","hist-svg");
  svg.setAttribute("role","img");
  svg.setAttribute("aria-label",TR("evolucion_del_espacio_usado_por_unidad_a_lo_larg"));
  const px=(i)=>ML+(W-ML-MR)*(regs.length===1?0.5:i/(regs.length-1));
  const py=(gb)=>MT+(H-MT-MB)*(1-gb/maxY);
  // Rejilla y etiquetas del eje Y (0, 25, 50, 75 y 100 % del máximo).
  for(let k=0;k<=4;k++){
    const gb=maxY*k/4, y=py(gb);
    const line=document.createElementNS(HIST_NS,"line");
    line.setAttribute("x1",ML); line.setAttribute("x2",W-MR);
    line.setAttribute("y1",y); line.setAttribute("y2",y);
    line.setAttribute("stroke","rgba(255,255,255,.08)");
    svg.appendChild(line);
    const txt=document.createElementNS(HIST_NS,"text");
    txt.setAttribute("x",ML-8); txt.setAttribute("y",y+4);
    txt.setAttribute("text-anchor","end");
    txt.setAttribute("fill","#8b93a1"); txt.setAttribute("font-size","11");
    txt.textContent=histEtiquetaGB(gb);
    svg.appendChild(txt);
  }
  // Etiquetas del eje X: primera y última fecha (centrada si hay 1 registro).
  const fechas=regs.map(r=>histFechaCorta(r.fecha));
  const marcas=regs.length===1?[0]:[0,regs.length-1];
  for(const i of marcas){
    const txt=document.createElementNS(HIST_NS,"text");
    txt.setAttribute("x",px(i)); txt.setAttribute("y",H-8);
    txt.setAttribute("text-anchor",regs.length===1?"middle":(i===0?"start":"end"));
    txt.setAttribute("fill","#8b93a1"); txt.setAttribute("font-size","11");
    txt.textContent=fechas[i];
    svg.appendChild(txt);
  }
  // Series: polilínea (2+ puntos por unidad) + círculos con <title> nativo.
  unidades.forEach((letra,idx)=>{
    const pts=porUnidad[letra];
    const color=HIST_COLORES[idx%HIST_COLORES.length];
    if(pts.length>1){
      const poly=document.createElementNS(HIST_NS,"polyline");
      poly.setAttribute("points",pts.map(p=>px(p.indice)+","+py(p.gb)).join(" "));
      poly.setAttribute("fill","none");
      poly.setAttribute("stroke",color);
      poly.setAttribute("stroke-width","2");
      poly.setAttribute("stroke-linejoin","round");
      svg.appendChild(poly);
    }
    for(const p of pts){
      const c=document.createElementNS(HIST_NS,"circle");
      c.setAttribute("cx",px(p.indice)); c.setAttribute("cy",py(p.gb));
      c.setAttribute("r","3.5"); c.setAttribute("fill",color);
      const titulo=document.createElementNS(HIST_NS,"title");
      titulo.textContent=letra+" — "+(p.fecha||"?")+" · "+p.gb.toFixed(1)+TR("gb_usados");
      c.appendChild(titulo);
      svg.appendChild(c);
    }
  });
  cont.appendChild(svg);
  // Leyenda por unidad.
  const ley=document.createElement("div"); ley.className="hist-leyenda";
  unidades.forEach((letra,idx)=>{
    const item=document.createElement("span"); item.className="hist-ley-item";
    const mk=document.createElement("span"); mk.className="muestra";
    mk.style.background=HIST_COLORES[idx%HIST_COLORES.length];
    const tx=document.createElement("span"); tx.textContent=fmtRuta(letra);
    item.appendChild(mk); item.appendChild(tx); ley.appendChild(item);
  });
  cont.appendChild(ley);
  if(regs.length===1){
    const nota=document.createElement("div"); nota.className="subtitulo";
    nota.style.marginTop="10px"; nota.style.marginBottom="0";
    nota.textContent=TR("ejecuta_un_segundo_escaneo_para_ver_la_tendencia");
    cont.appendChild(nota);
  }
  // v1.5.0: resumen discreto de evolución TBW si el historial guarda snapshots SMART.
  const seriesTbw=new Map();
  for(const r of regs){
    if(!r||!Array.isArray(r.smart))continue;
    for(const s of r.smart){
      if(!s||!_numValido(s.tbw_tb))continue;
      const clave=String(s.device_id!=null?("dev"+s.device_id):(s.modelo||"disco"));
      if(!seriesTbw.has(clave))seriesTbw.set(clave,{modelo:s.modelo||TR("disco"),letras:Array.isArray(s.letras)?s.letras:[],valores:[]});
      seriesTbw.get(clave).valores.push(Number(s.tbw_tb));
    }
  }
  if(seriesTbw.size>0){
    const partes=[];
    seriesTbw.forEach(info=>{
      const ini=info.valores[0], fin=info.valores[info.valores.length-1];
      const etq=(info.letras.length?"["+info.letras.join(", ")+"] ":"")+info.modelo;
      if(info.valores.length>1){
        const dif=Math.max(0,fin-ini);
        partes.push(etq+": "+fin.toFixed(2)+" TB (+"+dif.toFixed(2)+" TB)");
      }else{
        partes.push(etq+": "+fin.toFixed(2)+" TB");
      }
    });
    const tbwDiv=document.createElement("div"); tbwDiv.className="hist-smart-tbw";
    tbwDiv.textContent="Escrituras acumuladas (TBW): "+partes.join(" \u00b7 ");
    cont.appendChild(tbwDiv);
  }
  return cont;
}
function renderHistorial(){
  const t=tarjeta(TR("evolucion_del_almacenamiento"),TR("espacio_usado_gb_por_unidad_a_lo_largo_de_los_es"));
  const cuerpo=document.createElement("div"); cuerpo.className="hist-cuerpo";
  if(HIST.datos==null&&!HIST.cargando){
    // Primera carga: placeholder y repintado de la pestaña al llegar los datos.
    cargarHistorial().then(()=>{ try{ if(TAB==="resumen")renderTabs(); }catch(e){ /* el repintado no debe congelar */ } });
  }
  if(HIST.datos!=null){
    cuerpo.appendChild(construirGraficoHistorial(HIST.datos));
  }else{
    const p=document.createElement("div"); p.className="subtitulo";
    p.style.marginBottom="0"; p.textContent=TR("cargando_historial");
    cuerpo.appendChild(p);
  }
  t.appendChild(cuerpo);
  $("contenido").appendChild(t);
}
function renderApps(res){
  const apps=(res.apps||[]).filter(a=>!FILTRO.apps||a.nombre.toLowerCase().includes(FILTRO.apps));
  const t=tarjeta(TR("aplicaciones_y_juegos"),TR("instalacion_datos_de_usuario_appdata_programdata")+fmtNum(apps.length)+TRP("resultado_s",apps.length));
  const busc=document.createElement("div"); busc.className="buscador";
  const inp=document.createElement("input"); inp.type="text"; inp.placeholder=TR("buscar_aplicacion_o_juego"); inp.value=FILTRO.apps;
  inp.addEventListener("input",()=>{FILTRO.apps=inp.value.trim().toLowerCase();VISTO.apps=15;if(TAB==="apps")renderTabs();});
  busc.appendChild(inp); t.appendChild(busc);
  const visibles=apps.slice(0,VISTO.apps);
  for(const a of visibles){
    const mayor=a.componentes[0];
    const tipos=[...new Set(a.componentes.map(c=>APP_TIPO_TXT(c.tipo)))].join(" \u00b7 ");
    t.appendChild(filaExpandible(a.nombre,tipos+" \u2014 "+a.componentes.length+TRP("componente_s",a.componentes.length),a.total,mayor?mayor.ruta:"",(panel)=>{
      // Botón «Buscar restos»: tras desinstalar una app, busca carpetas
      // residuales en %APPDATA%, %LOCALAPPDATA% y %PROGRAMDATA%.
      const b=document.createElement("button"); b.className="btn btn-mini"; b.textContent=TR("buscar_restos");
      b.title=TR("busca_las_carpetas_que_esta_app_deja_atras_en_ap");
      b.addEventListener("click",()=>buscarRestos(a.nombre));
      const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px";
      nota.textContent=TR("restos_carpetas_residuales_en_appdata_programdat");
      panel.appendChild(b); panel.appendChild(nota);
    }));
  }
  if(apps.length>VISTO.apps){
    const b=document.createElement("button"); b.className="btn btn-mini btn-mostrar";
    b.textContent=TR("mostrar_mas")+Math.min(15,apps.length-VISTO.apps)+TR("of_sep")+(apps.length-VISTO.apps)+TR("restantes_close");
    b.addEventListener("click",()=>{VISTO.apps+=15;renderTabs();});
    t.appendChild(b);
  }
  $("contenido").appendChild(t);
  renderRestosCard($("contenido"));
}
function renderCarpetas(res){
  const carpetas=(res.top_carpetas||[]).filter(([r])=>!FILTRO.carpetas||String(r).toLowerCase().includes(FILTRO.carpetas));
  const t1=tarjeta(TR("carpetas_mas_pesadas"),TR("tamano_recursivo_real_incluye_subcarpetas")+fmtNum(carpetas.length)+TRP("resultado_s",carpetas.length));
  const b1=document.createElement("div"); b1.className="buscador";
  const i1=document.createElement("input"); i1.type="text"; i1.placeholder=TR("buscar_carpeta"); i1.value=FILTRO.carpetas;
  i1.addEventListener("input",()=>{FILTRO.carpetas=i1.value.trim().toLowerCase();VISTO.carpetas=15;if(TAB==="carpetas")renderTabs();});
  b1.appendChild(i1); t1.appendChild(b1);
  for(const [ruta,bytes] of carpetas.slice(0,VISTO.carpetas)){
    t1.appendChild(filaExpandible(fmtRuta(ruta),TR("carpeta_recursiva"),bytes,ruta,null));
  }
  if(carpetas.length>VISTO.carpetas){
    const bb=document.createElement("button"); bb.className="btn btn-mini btn-mostrar";
    bb.textContent=TR("mostrar_mas")+Math.min(15,carpetas.length-VISTO.carpetas)+TR("of_sep")+(carpetas.length-VISTO.carpetas)+TR("restantes_close");
    bb.addEventListener("click",()=>{VISTO.carpetas+=15;renderTabs();});
    t1.appendChild(bb);
  }
  $("contenido").appendChild(t1);
  // El backend serializa `grandes` como objetos {bytes,ruta}; se acepta
  // también el par [bytes,ruta] por compatibilidad con cachés antiguas.
  const gPar=g=>Array.isArray(g)?g:[g&&g.bytes||0,g&&g.ruta||""];
  const grandes=(res.grandes||[]).filter(g=>!FILTRO.grandes||String(gPar(g)[1]).toLowerCase().includes(FILTRO.grandes));
  const t2=tarjeta(TR("archivos_grandes"),TR("mas_de_200_mb_cada_uno")+fmtNum(grandes.length)+TRP("resultado_s",grandes.length));
  const b2=document.createElement("div"); b2.className="buscador";
  const i2=document.createElement("input"); i2.type="text"; i2.placeholder=TR("buscar_archivo"); i2.value=FILTRO.grandes;
  i2.addEventListener("input",()=>{FILTRO.grandes=i2.value.trim().toLowerCase();VISTO.grandes=15;if(TAB==="carpetas")renderTabs();});
  b2.appendChild(i2); t2.appendChild(b2);
  for(const g of grandes.slice(0,VISTO.grandes)){
    const [bytes,ruta]=gPar(g);
    const idx=ruta.lastIndexOf("\\");
    const nombre=idx>=0?ruta.substring(idx+1):ruta;
    const carpeta=idx>0?fmtRuta(ruta.substring(0,idx)):"";
    t2.appendChild(filaExpandible(nombre,carpeta,bytes,ruta,null));
  }
  if(grandes.length>VISTO.grandes){
    const bb=document.createElement("button"); bb.className="btn btn-mini btn-mostrar";
    bb.textContent=TR("mostrar_mas")+Math.min(15,grandes.length-VISTO.grandes)+TR("of_sep")+(grandes.length-VISTO.grandes)+TR("restantes_close");
    bb.addEventListener("click",()=>{VISTO.grandes+=15;renderTabs();});
    t2.appendChild(bb);
  }
  $("contenido").appendChild(t2);
  // Herramientas de gestión: archivos pesados y detector de duplicados.
  renderPesadosCard($("contenido"));
  renderDupsCard($("contenido"));
}

// ===========================================================================
// Gestión de almacenamiento: archivos pesados, duplicados y restos de apps
// ===========================================================================
function almFmtFecha(ms){
  if(!ms||!isFinite(Number(ms)))return TR("fecha_desconocida");
  try{ return new Date(Number(ms)*1000).toLocaleDateString(LOC_IDIOMA(),{year:"numeric",month:"short",day:"numeric"}); }
  catch(e){ return TR("fecha_desconocida"); }
}
function almNombreCarpeta(ruta){
  const r=String(ruta==null?"":ruta).replace(/[\\/]+$/,"");
  const i=Math.max(r.lastIndexOf("\\"),r.lastIndexOf("/"));
  return i>0?r.substring(0,i):r;
}
function almNombreArchivo(ruta){
  const r=String(ruta==null?"":ruta);
  const i=Math.max(r.lastIndexOf("\\"),r.lastIndexOf("/"));
  return i>=0&&i<r.length-1?r.substring(i+1):r;
}

// ---- Buscador de archivos pesados ------------------------------------------
function renderPesadosCard(cont){
  const t=tarjeta(TR("archivos_pesados"),TR("localiza_archivos_grandes_olvidados_por_tamano_m"));
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const lbl1=document.createElement("label"); lbl1.className="alm-lbl"; lbl1.textContent=TR("carpeta"); lbl1.htmlFor="pesadosRuta";
  const inp=document.createElement("input"); inp.id="pesadosRuta"; inp.type="text"; inp.className="alm-input";
  const sugerida=(PESADOS.estado&&PESADOS.estado.sugerida)||"";
  inp.placeholder=sugerida||TR("ruta_de_la_carpeta_a_buscar");
  inp.value=PESADOS.ruta;
  inp.addEventListener("input",()=>{PESADOS.ruta=inp.value.trim();});
  const lbl2=document.createElement("label"); lbl2.className="alm-lbl"; lbl2.textContent=TR("minimo"); lbl2.htmlFor="pesadosMin";
  const sel=document.createElement("select"); sel.id="pesadosMin"; sel.className="alm-sel";
  for(const [v,txt] of [["100","\u2265 100 MB"],["500","\u2265 500 MB"],["1000","\u2265 1 GB"],["custom",TR("personalizado_ellipsis")]]){
    const o=document.createElement("option"); o.value=v; o.textContent=txt; sel.appendChild(o);
  }
  sel.value=PESADOS.minMB;
  const inpC=document.createElement("input"); inpC.id="pesadosCustom"; inpC.type="number"; inpC.min="1"; inpC.step="1";
  inpC.className="alm-num"+(PESADOS.minMB==="custom"?"":" oculto"); inpC.value=PESADOS.custom;
  inpC.title=TR("tamano_minimo_en_mb");
  inpC.addEventListener("input",()=>{PESADOS.custom=inpC.value.trim();});
  sel.addEventListener("change",()=>{
    PESADOS.minMB=sel.value;
    inpC.classList.toggle("oculto",sel.value!=="custom");
  });
  const lbl3=document.createElement("label"); lbl3.className="alm-lbl"; lbl3.textContent=TR("categoria"); lbl3.htmlFor="pesadosCat";
  const selCat=document.createElement("select"); selCat.id="pesadosCat"; selCat.className="alm-sel";
  for(const [v,txt] of [["todo",TR("todas")],["iso","ISO (.iso)"],["comprimidos",TR("cat_comprimidos_ext")],["instaladores",TR("cat_instaladores_ext")],["videos",TR("videos")]]){
    const o=document.createElement("option"); o.value=v; o.textContent=txt; selCat.appendChild(o);
  }
  selCat.value=PESADOS.categoria;
  selCat.addEventListener("change",()=>{PESADOS.categoria=selCat.value;});
  const btn=document.createElement("button"); btn.id="btnPesados"; btn.className="btn primario"; btn.textContent=TR("buscar");
  btn.addEventListener("click",()=>lanzarPesados(btn));
  fila.appendChild(lbl1); fila.appendChild(inp); fila.appendChild(lbl2); fila.appendChild(sel);
  fila.appendChild(inpC); fila.appendChild(lbl3); fila.appendChild(selCat); fila.appendChild(btn);
  const res=document.createElement("div"); res.id="pesadosResultado";
  t.appendChild(fila); t.appendChild(res);
  cont.appendChild(t);
  renderPesadosResultado();
}
async function lanzarPesados(btn){
  if(btn){btn.disabled=true;btn.textContent=TR("lanzando");}
  let minBytes;
  if(PESADOS.minMB==="custom"){
    const mb=Number(PESADOS.custom);
    if(!isFinite(mb)||mb<=0){
      PESADOS.estado={running:false,resultado:null,raiz:PESADOS.ruta,
        error:TR("indica_un_tamano_minimo_personalizado_valido_mb"),
        sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
      if(btn){btn.disabled=false;btn.textContent=TR("buscar");}
      renderPesadosResultado();
      return;
    }
    minBytes=Math.round(mb*1024*1024);
  }else{
    minBytes=Number(PESADOS.minMB)*1024*1024;
  }
  if(!PESADOS.ruta)PESADOS.ruta=(PESADOS.estado&&PESADOS.estado.sugerida)||"";
  if(!PESADOS.ruta){
    PESADOS.estado={running:false,resultado:null,error:TR("falta_la_carpeta_a_buscar"),sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
    if(btn){btn.disabled=false;btn.textContent=TR("buscar");}
    renderPesadosResultado();
    return;
  }
  try{
    await api("/api/almacenamiento/pesados",{ruta:PESADOS.ruta,min_bytes:minBytes,categoria:PESADOS.categoria});
    detenerPollPesados();
    PESADOS.estado={running:true,raiz:PESADOS.ruta,archivos:0,bytes:0,
      resultado:null,min_bytes:minBytes,categoria:PESADOS.categoria,
      sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
    renderPesadosResultado();
    iniciarPollPesados();
  }catch(err){
    PESADOS.estado={running:false,resultado:null,raiz:PESADOS.ruta,
      error:String(err&&err.message?err.message:err),
      sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
    renderPesadosResultado();
  }finally{ if(btn){btn.disabled=false;btn.textContent=TR("buscar");} }
}
function iniciarPollPesados(){
  if(PESADOS.timer)return;
  PESADOS.timer=setInterval(tickPesados,1000);
}
function detenerPollPesados(){
  if(PESADOS.timer){clearInterval(PESADOS.timer);PESADOS.timer=null;}
}
async function tickPesados(){
  try{
    const r=await apiGet("/api/almacenamiento/pesados");
    PESADOS.estado=r;
    if(!r.running)detenerPollPesados();
  }catch(err){
    detenerPollPesados();
    if(PESADOS.estado)PESADOS.estado={...PESADOS.estado,running:false,
      error:String(err&&err.message?err.message:err)};
  }
  if(TAB==="carpetas")renderPesadosResultado();
}
function renderPesadosResultado(){
  const cont=$("pesadosResultado"); if(!cont)return;
  cont.innerHTML="";
  const est=PESADOS.estado;
  if(!est){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("elige_una_carpeta_un_tamano_minimo_y_una_categor");
    cont.appendChild(p); return;
  }
  if(est.running){
    const p=document.createElement("div"); p.className="alm-progreso";
    p.textContent=TR("buscando")+" "+fmtNum(est.archivos||0)+TR("archivos_analizados")+fmtBytes(est.bytes||0)+(est.actual?" \u2014 "+est.actual:"");
    cont.appendChild(p); return;
  }
  if(est.error){
    const p=document.createElement("div"); p.className="alm-error";
    p.textContent=TR("k")+est.error; cont.appendChild(p); return;
  }
  if(!est.raiz){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("elige_una_carpeta_un_tamano_minimo_y_una_categor");
    cont.appendChild(p); return;
  }
  const res=est.resultado||[];
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  const minTxt=est.min_bytes?fmtBytes(est.min_bytes):"";
  resumen.textContent=(res.length?fmtNum(res.length)+TRP("archivo_s",res.length)+minTxt+TR("en_ruta")+fmtRuta(RAIZ_TXT(est.raiz)):TR("no_se_encontraron_archivos_con_esos_filtros_en")+fmtRuta(RAIZ_TXT(est.raiz)))+(est.transcurrida_s!=null?TR("analisis_en")+est.transcurrida_s+" s":"");
  cont.appendChild(resumen);
  const MAX_FILAS=100;
  for(const f of res.slice(0,MAX_FILAS)){
    cont.appendChild(filaExpandible(almNombreArchivo(f.ruta),almNombreCarpeta(f.ruta)+" \u00b7 "+(f.ext||""),f.bytes,f.ruta,null));
  }
  if(res.length>MAX_FILAS){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("se_muestran_los")+MAX_FILAS+TR("mas_pesados_de")+fmtNum(res.length)+".";
    cont.appendChild(p);
  }
}

// ---- Detector de duplicados por carpeta -------------------------------------
function renderDupsCard(cont){
  const t=tarjeta(TR("buscar_duplicados_en_carpeta"),TR("deteccion_en_3_fases_tamano_exacto_hash_parcial"));
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const lbl=document.createElement("label"); lbl.className="alm-lbl"; lbl.textContent=TR("carpeta"); lbl.htmlFor="dupsRuta";
  const inp=document.createElement("input"); inp.id="dupsRuta"; inp.type="text"; inp.className="alm-input";
  const sugerida=(DUPS.estado&&DUPS.estado.sugerida)||"";
  inp.placeholder=sugerida||"C:\\Users\\...\\Downloads";
  inp.value=DUPS.ruta;
  inp.addEventListener("input",()=>{DUPS.ruta=inp.value.trim();});
  const btn=document.createElement("button"); btn.id="btnDups"; btn.className="btn primario"; btn.textContent=TR("buscar_duplicados");
  btn.addEventListener("click",()=>lanzarDups(btn));
  fila.appendChild(lbl); fila.appendChild(inp); fila.appendChild(btn);
  const nota=document.createElement("div"); nota.className="winsxs-nota";
  nota.textContent=TR("se_bloquean_las_rutas_criticas_del_sistema_windo");
  const res=document.createElement("div"); res.id="dupsResultado";
  t.appendChild(fila); t.appendChild(nota); t.appendChild(res);
  cont.appendChild(t);
  renderDupsResultado();
}
async function lanzarDups(btn){
  if(btn){btn.disabled=true;btn.textContent=TR("analizando");}
  if(!DUPS.ruta)DUPS.ruta=(DUPS.estado&&DUPS.estado.sugerida)||"";
  if(!DUPS.ruta){
    DUPS.msg=TR("falta_la_carpeta_a_analizar");
    if(btn){btn.disabled=false;btn.textContent=TR("buscar_duplicados");}
    renderDupsResultado(); return;
  }
  DUPS.sel.clear(); DUPS.msg=null;
  try{
    const r=await api("/api/almacenamiento/duplicados",{ruta:DUPS.ruta});
    detenerPollDups();
    DUPS.estado={running:true,ruta:r.ruta,scan_id:r.scan_id,grupos:null,
      archivos:0,bytes:0,sugerida:(DUPS.estado&&DUPS.estado.sugerida)||""};
    renderDupsResultado();
    iniciarPollDups();
  }catch(err){
    DUPS.estado={running:false,grupos:null,scan_id:null,ruta:DUPS.ruta,
      error:String(err&&err.message?err.message:err),
      sugerida:(DUPS.estado&&DUPS.estado.sugerida)||""};
    renderDupsResultado();
  }finally{ if(btn){btn.disabled=false;btn.textContent=TR("buscar_duplicados");} }
}
function iniciarPollDups(){
  if(DUPS.timer)return;
  DUPS.timer=setInterval(tickDups,1000);
}
function detenerPollDups(){
  if(DUPS.timer){clearInterval(DUPS.timer);DUPS.timer=null;}
}
async function tickDups(){
  try{
    const r=await apiGet("/api/almacenamiento/duplicados");
    DUPS.estado=r;
    if(!r.running)detenerPollDups();
  }catch(err){
    detenerPollDups();
    if(DUPS.estado)DUPS.estado={...DUPS.estado,running:false,
      error:String(err&&err.message?err.message:err)};
  }
  if(TAB==="carpetas")renderDupsResultado();
}
function dupsSelEnGrupo(grupo){
  let n=0;
  for(const f of grupo.lista||[])if(DUPS.sel.has(f.ruta))n++;
  return n;
}
function renderDupsResultado(){
  const cont=$("dupsResultado"); if(!cont)return;
  cont.innerHTML="";
  const est=DUPS.estado;
  if(DUPS.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(DUPS.msg.charAt(0)==="\u26a0"?" error":"");
    m.textContent=DUPS.msg; cont.appendChild(m);
  }
  if(!est){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("elige_una_carpeta_por_defecto_descargas_y_pulsa");
    cont.appendChild(p); return;
  }
  if(est.running){
    const p=document.createElement("div"); p.className="alm-progreso";
    p.textContent=TR("analizando")+" "+fmtNum(est.archivos||0)+TR("archivos_2")+fmtBytes(est.bytes||0)+(est.actual?" \u2014 "+est.actual:"");
    cont.appendChild(p); return;
  }
  if(est.error){
    const p=document.createElement("div"); p.className="alm-error";
    p.textContent=TR("k")+est.error; cont.appendChild(p); return;
  }
  if(!est.ruta){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("elige_una_carpeta_por_defecto_descargas_y_pulsa");
    cont.appendChild(p); return;
  }
  const grupos=est.grupos||[];
  if(!grupos.length){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("no_se_encontraron_duplicados_en")+fmtRuta(est.ruta||"")+" ("+fmtNum(est.archivos||0)+TR("archivos_analizados_2")+(est.transcurrida_s!=null?", "+est.transcurrida_s+" s":"")+")";
    cont.appendChild(p); return;
  }
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  resumen.textContent=fmtNum(grupos.length)+plural(" grupo(s) de duplicados \u00b7 recuperable ",grupos.length)+fmtBytes(est.ahorro_bytes||0)+TR("carpeta_3")+fmtRuta(est.ruta||"");
  cont.appendChild(resumen);
  const MAX_GRUPOS=50;
  grupos.slice(0,MAX_GRUPOS).forEach((g,gi)=>{
    const caja=document.createElement("div"); caja.className="dups-grupo";
    const cab=document.createElement("div"); cab.className="dups-cab";
    const info=document.createElement("div"); info.className="dups-info";
    const tit=document.createElement("div"); tit.className="dups-titulo";
    tit.textContent=fmtNum(g.archivos)+TR("archivos_identicos")+fmtBytes(g.bytes)+TR("cada_uno");
    const sub=document.createElement("div"); sub.className="dups-sub";
    sub.textContent="Recuperable: "+fmtBytes(g.ahorro_bytes||0)+" \u00b7 modificados: "+almFmtFecha(g.fecha);
    info.appendChild(tit); info.appendChild(sub);
    const btnG=document.createElement("button"); btnG.className="btn btn-mini";
    const total=(g.lista||[]).length;
    const actualizarBtn=()=>{
      const sel=dupsSelEnGrupo(g);
      btnG.disabled=sel===0||sel>=total;
      btnG.textContent=sel>=total?TR("conserva_al_menos_una_copia"):(TR("enviar")+sel+TR("a_la_papelera"));
      btnG.title=sel>=total?TR("para_enviar_copias_debes_dejar_siempre_al_menos"):"";
    };
    btnG.addEventListener("click",()=>enviarDupsGrupo(g,btnG));
    cab.appendChild(info); cab.appendChild(btnG);
    caja.appendChild(cab);
    for(const f of g.lista||[]){
      const filaA=document.createElement("div"); filaA.className="dups-archivo";
      const chk=document.createElement("input"); chk.type="checkbox"; chk.className="chk-seguro";
      chk.checked=DUPS.sel.has(f.ruta);
      const inf=document.createElement("div"); inf.className="dups-arch-info";
      const nom=document.createElement("div"); nom.className="dups-arch-nom"; nom.textContent=f.nombre;
      const sb=document.createElement("div"); sb.className="dups-arch-sub";
      sb.textContent=fmtRuta(almNombreCarpeta(f.ruta))+" \u00b7 "+almFmtFecha(f.fecha_mod);
      inf.appendChild(nom); inf.appendChild(sb);
      const tam=document.createElement("div"); tam.className="dups-arch-tam"; tam.textContent=fmtBytes(g.bytes);
      chk.addEventListener("change",()=>{
        if(chk.checked)DUPS.sel.add(f.ruta); else DUPS.sel.delete(f.ruta);
        actualizarBtn();
      });
      filaA.appendChild(chk); filaA.appendChild(inf); filaA.appendChild(tam);
      caja.appendChild(filaA);
    }
    actualizarBtn();
    cont.appendChild(caja);
  });
  if(grupos.length>MAX_GRUPOS){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("se_muestran_los")+MAX_GRUPOS+TR("grupos_con_mayor_espacio_recuperable");
    cont.appendChild(p);
  }
}
async function enviarDupsGrupo(g,btn){
  const scanId=DUPS.estado&&DUPS.estado.scan_id;
  if(!scanId)return;
  const total=(g.lista||[]).length;
  const rutas=(g.lista||[]).filter(f=>DUPS.sel.has(f.ruta)).map(f=>f.ruta);
  // Guardia de seguridad (el backend la vuelve a comprobar): nunca todas las copias.
  if(!rutas.length||rutas.length>=total)return;
  if(!window.confirm(TR("se_enviaran")+rutas.length+TRP("archivo_s_a_la_papelera_de_reciclaje_quedan_recu",rutas.length)+(total-rutas.length)+TRP("copia_s_en_su_carpeta_original_continuar",rutas.length)))return;
  btn.disabled=true; const txt=btn.textContent; btn.textContent=TR("enviando");
  try{
    const r=await api("/api/almacenamiento/duplicados/papelera",{scan_id:scanId,rutas});
    DUPS.msg="\u2713 "+(r.movidas||0)+TRP("archivo_s_enviados_a_la_papelera",r.movidas||0)+fmtBytes(r.liberado_bytes||0)+TR("recuperables_vuelve_a_buscar_para_actualizar_los");
    DUPS.estado={running:false,grupos:null,scan_id:null,ruta:(DUPS.estado&&DUPS.estado.ruta)||"",
      ahorro_bytes:0,sugerida:(DUPS.estado&&DUPS.estado.sugerida)||""};
    DUPS.sel.clear();
  }catch(err){
    DUPS.msg=TR("k")+(err&&err.message?err.message:String(err));
    btn.disabled=false; btn.textContent=txt;
  }
  renderDupsResultado();
}

// ---- Restos tras desinstalar (pestaña «Aplicaciones y juegos») --------------
async function buscarRestos(nombre){
  RESTOS.nombre=nombre; RESTOS.cargando=true; RESTOS.items=null;
  RESTOS.sel.clear(); RESTOS.msg=null;
  renderTabs();
  try{
    const r=await api("/api/apps/restos",{nombre});
    RESTOS.items=r.restos||[];
  }catch(err){
    RESTOS.items=[];
    RESTOS.msg=TR("error")+(err&&err.message?err.message:String(err));
  }
  RESTOS.cargando=false;
  renderTabs();
}
function renderRestosCard(cont){
  if(!RESTOS.nombre)return;
  const t=tarjeta(TR("restos_de")+RESTOS.nombre+TR("quote_close"),TR("carpetas_que_coinciden_con_esta_aplicacion_en_ap"));
  if(RESTOS.cargando){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("buscando_restos"); t.appendChild(p);
    cont.appendChild(t); return;
  }
  if(RESTOS.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(RESTOS.msg.charAt(0)==="\u26a0"?" error":"");
    m.textContent=RESTOS.msg; t.appendChild(m);
  }
  const items=RESTOS.items||[];
  if(!items.length){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("no_se_encontraron_carpetas_de_restos_para_esta_a");
    t.appendChild(p); cont.appendChild(t); return;
  }
  const totalBytes=items.reduce((a,i)=>a+(i.bytes||0),0);
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  resumen.textContent=fmtNum(items.length)+TRP("carpeta_s",items.length)+fmtBytes(totalBytes)+" estimados";
  t.appendChild(resumen);
  for(const it of items){
    const filaR=document.createElement("div"); filaR.className="restos-fila";
    const chk=document.createElement("input"); chk.type="checkbox"; chk.className="chk-seguro";
    chk.checked=RESTOS.sel.has(it.ruta);
    const inf=document.createElement("div"); inf.className="restos-info";
    const nom=document.createElement("div"); nom.className="restos-nom"; nom.textContent=it.nombre||almNombreArchivo(it.ruta);
    const sb=document.createElement("div"); sb.className="restos-sub"; sb.textContent=fmtRuta(it.ruta)+" \u00b7 "+fmtNum(it.archivos||0)+TRP("archivo_s_2",it.archivos||0);
    inf.appendChild(nom); inf.appendChild(sb);
    const tam=document.createElement("div"); tam.className="restos-tam"; tam.textContent=fmtBytes(it.bytes||0);
    chk.addEventListener("change",()=>{
      if(chk.checked)RESTOS.sel.add(it.ruta); else RESTOS.sel.delete(it.ruta);
      actualizarBtn();
    });
    filaR.appendChild(chk); filaR.appendChild(inf); filaR.appendChild(tam);
    t.appendChild(filaR);
  }
  const pie=document.createElement("div"); pie.className="barra-seleccion";
  const btnE=document.createElement("button"); btnE.className="btn primario";
  const actualizarBtn=()=>{
    const n=RESTOS.sel.size;
    btnE.disabled=!n;
    btnE.textContent=n?(TR("enviar")+n+TR("a_la_papelera")):TR("enviar_a_la_papelera");
  };
  btnE.addEventListener("click",async()=>{
    const rutas=[...RESTOS.sel];
    if(!rutas.length)return;
    if(!window.confirm(TR("se_enviaran")+rutas.length+TRP("carpeta_s_de_restos_a_la_papelera_de_reciclaje_q",rutas.length)))return;
    btnE.disabled=true; btnE.textContent=TR("enviando");
    try{
      const r=await api("/api/almacenamiento/papelera",{rutas});
      RESTOS.msg="\u2713 "+(r.movidas||0)+TRP("elemento_s_enviados_a_la_papelera",r.movidas||0)+fmtBytes(r.liberado_bytes||0)+") \u2014 recuperables.";
      RESTOS.items=[]; RESTOS.sel.clear();
    }catch(err){
      RESTOS.msg=TR("k")+(err&&err.message?err.message:String(err));
    }
    renderTabs();
  });
  pie.appendChild(btnE); t.appendChild(pie);
  actualizarBtn();
  cont.appendChild(t);
}
// Carga inicial (una vez) del estado de pesados/duplicados: rutas sugeridas y
// reanudar el sondeo si quedara alg\u00fan an\u00e1lisis en curso al recargar la p\u00e1gina.
function cargarEstadosAlm(){
  if(!PESADOS.estado&&!PESADOS.timer){
    apiGet("/api/almacenamiento/pesados").then(r=>{
      PESADOS.estado=r;
      if(r.running)iniciarPollPesados();
      if(TAB==="carpetas")renderPesadosResultado();
    }).catch(()=>{});
  }
  if(!DUPS.estado&&!DUPS.timer){
    apiGet("/api/almacenamiento/duplicados").then(r=>{
      DUPS.estado=r;
      if(r.running)iniciarPollDups();
      if(TAB==="carpetas")renderDupsResultado();
    }).catch(()=>{});
  }
}

async function ejecutarLimpieza(indices,alFinalizar){
  // Función global: la usan tanto los botones «Limpiar este» como el botón
  // de confirmación del modal, cuyo manejador vive en el ámbito superior.
  const recs=(RES&&RES.recomendaciones)||[];
  // Descartar cualquier índice desactivado (requiere_admin) que haya llegado
  // a SEL por cualquier motivo, antes de enviar la petición.
  const desactivados=new Set(recs.filter(r=>r.requiere_admin).map(r=>r.indice));
  indices=indices.filter(i=>!desactivados.has(i));
  if(!indices.length){
    AVISO_RESULTADO=TR("no_hay_elementos_seleccionables_para_limpiar");
    renderTabs();
    return null;
  }
  const scanId=(RES&&RES.seguro_scan_id)||"";
  try{
    const r2=await api("/api/clean",{scan_id:scanId,indices});
    if(r2.ok){
      for(const i of indices)LIMPIADO.add(i);
      const partes=[(r2.dry_run?TR("simulacion"):TR("limpieza"))+": "+fmtBytes(r2.liberado_bytes)+TR("liberados_sep")+fmtNum(r2.archivos_borrados)+TR("archivos_borrados")];
      if(r2.omitidos_permisos)partes.push(fmtNum(r2.omitidos_permisos)+TR("omitidos_por_permisos"));
      if(r2.omitidos_en_uso)partes.push(fmtNum(r2.omitidos_en_uso)+TR("omitidos_por_estar_en_uso"));
      AVISO_RESULTADO=partes.join(" ·")+TR("detalle_log");
      alFinalizar&&alFinalizar(r2); renderTabs();
      return r2;
    }
    throw new Error(r2.error||TR("val_desconocido"));
  }catch(err){
    AVISO_RESULTADO=TR("error_al_limpiar")+(err&&err.message?err.message:String(err));
    renderTabs();
    return null;
  }
}
// ---- Limpieza (v1.2): subcategorías del agrupado SEGURO ---------------------
// Orden de aparición y etiquetas de los grupos visuales (Sistema /
// Navegadores / Shaders GPU / Desarrollo). Una subcategoría desconocida
// caería al final con su clave tal cual (no debería ocurrir).
const SUBCATS=[["sistema","Sistema"],["navegadores","Navegadores"],["gpu","Shaders GPU"],["desarrollo","Desarrollo"],["gaming","Gaming"]];
const SUBCAT_KEYS={sistema:"sub_sistema",navegadores:"sub_navegadores",gpu:"sub_gpu",desarrollo:"sub_desarrollo",gaming:"sub_gaming"};
function SUBCAT_TXT(clave,etiqueta){const k=SUBCAT_KEYS[clave];return k?TR(k):etiqueta;}
// v2.0.x i18n: nombres del catálogo cerrado de recomendaciones de limpieza
// (generados por el backend con nombres fijos). Se mapean por nombre EXACTO;
// los patrones «Caché <App> (<detalle>)» se traducen con plantilla. Cualquier
// otro nombre (archivos/apps reales del usuario, p. ej. .gguf, pagefile.sys)
// pasa tal cual: son datos, no UI.
const LIMPIEZA_NOM_KEYS={
  "Papelera de reciclaje (todos los volúmenes)":"lim_papelera_todos",
  "Archivos temporales del usuario":"lim_temp_usuario",
  "Archivos temporales del sistema":"lim_temp_sistema",
  "Caché de Windows Update":"lim_cache_wu",
  "Volcados de fallos (CrashDumps)":"lim_crashdumps",
  "Volcados de memoria (Minidump)":"lim_minidumps",
  "Caché de pip":"lim_cache_pip",
  "Caché de npm (Local)":"lim_cache_npm_local",
  "Caché de npm (Roaming)":"lim_cache_npm_roaming",
  "Caché de pnpm":"lim_cache_pnpm",
  "Caché de uv":"lim_cache_uv",
  "Caché de NuGet (v3)":"lim_cache_nuget_v3",
  "Caché de NuGet (clásica)":"lim_cache_nuget_clasica",
  "Caché de Yarn":"lim_cache_yarn",
  "Caché de PyInstaller":"lim_cache_pyinstaller",
  "Caché de Gradle":"lim_cache_gradle",
  "Caché de Cargo":"lim_cache_cargo",
  "Redistribuibles de Steam (_CommonRedist)":"lim_steam_commonredist"
};
function LIMPIEZA_NOM_TXT(n){
  const s=String(n||"");
  const k=LIMPIEZA_NOM_KEYS[s];
  if(k)return TR(k);
  // v2.2 lote 9: «Redistribuibles de Steam (_CommonRedist · X)» (varias
  // bibliotecas): se traduce la base y se conserva el sufijo « · X)».
  const pref="Redistribuibles de Steam (_CommonRedist · ";
  if(s.startsWith(pref)&&s.endsWith(")"))return TR("lim_steam_commonredist")+" · "+s.slice(pref.length);
  const m=/^Caché (.+?) \((.*)\)$/.exec(s);
  if(m)return t("lim_cache_pat",{app:m[1],det:m[2]});
  return s;
}
// v2.0.x i18n: tipos de componente del escaneo (catálogo cerrado del backend:
// «Juego Steam», «Instalación», «ProgramData»). Se traducen SOLO al pintar.
const APP_TIPO_KEYS={"Juego Steam":"app_tipo_juego_steam","Instalación":"app_tipo_instalacion"};
function APP_TIPO_TXT(v){const k=APP_TIPO_KEYS[v];return k?TR(k):v;}
// v2.0.x i18n: nombres del catálogo cerrado de apps recomendadas que llevan
// anotación en español («Python (última versión)»). Los IDs winget y el resto
// de nombres (nombres de producto) no se tocan.
const RECAPP_NOM_KEYS={"Python (última versión)":"recapp_python_ultima"};
function RECAPP_NOM_TXT(n){const k=RECAPP_NOM_KEYS[n];return k?TR(k):n;}
function renderLimpieza(res){
  // Tarjeta de limpieza profunda (WinSxS) siempre visible, independientemente
  // de que haya recomendaciones de cachés o no.
  $("contenido").appendChild(renderWinsxsCard());
  const recs=res.recomendaciones||[];
  const seguro=recs.filter(r=>r.nivel==="VACIAR"&&!LIMPIADO.has(r.indice));
  const cuidado=recs.filter(r=>r.nivel==="CUIDADO"&&!LIMPIADO.has(r.indice));
  if(!seguro.length&&!cuidado.length){
    const t=tarjeta(TR("recomendaciones"),TR("nada_que_limpiar_de_momento_o_todo_ya_ha_sido_li"));
    $("contenido").appendChild(t);
    renderIaCard(); return;
  }
  function actualizarBarra(){
    // Los ítems desactivados (requiere_admin sin privilegios) no se cuentan
    // ni en el número de seleccionados ni en el total estimado.
    const sel=seguro.filter(r=>SEL.has(r.indice)&&!r.requiere_admin);
    const bytesSel=sel.reduce((a,r)=>a+r.bytes,0);
    const info=$("selInfo"); if(info)info.textContent=fmtNum(sel.length)+TRP("seleccionado_s",sel.length)+fmtBytes(bytesSel);
    const btn=$("btnVaciarSel");
    if(btn){btn.disabled=!sel.length;btn.textContent=sel.length?TR("vaciar_seleccionados")+fmtBytes(bytesSel)+")":TR("vaciar_seleccionados_2");}
    const todo=$("chkTodo");
    // v2.2 lote 9: los ítems opt-in (gpu/desarrollo/gaming) NO cuentan en
    // «Seleccionar todo»: se activan a mano.
    const seleccionables=seguro.filter(r=>!r.proceso_abierto&&!r.requiere_admin&&!r.opt_in);
    if(todo)todo.checked=seleccionables.length>0&&seleccionables.every(r=>SEL.has(r.indice));
  }
  function abrirModal(){
    AVISO=seguro.filter(r=>SEL.has(r.indice)&&!r.requiere_admin);
    const bytes=AVISO.reduce((a,r)=>a+r.bytes,0);
    $("modalResumen").textContent=TR("se_vaciaran")+fmtNum(AVISO.length)+TRP("elemento_s_por_un_total_estimado_de",AVISO.length)+fmtBytes(bytes)+" ("+fmtNum(bytes)+" bytes exactos): "+AVISO.map(r=>LIMPIEZA_NOM_TXT(r.nombre)).join(", ")+".";
    const hayPapelera=AVISO.some(r=>/papelera/i.test(r.nombre)||/\$Recycle/i.test(String(r.ruta||"")));
    $("modalAviso").classList.toggle("oculto",!hayPapelera);
    $("modalFondo").classList.remove("oculto");
  }
  const t=tarjeta(TR("recomendaciones"),TR("que_puedes_vaciar_con_seguridad_y_que_conviene_r"));
  const avisoLimpieza=document.createElement("div"); avisoLimpieza.id="avisoLimpieza"; avisoLimpieza.className="aviso-limpieza oculto";
  if(AVISO_RESULTADO){avisoLimpieza.textContent=AVISO_RESULTADO;avisoLimpieza.classList.remove("oculto");}
  t.appendChild(avisoLimpieza);
  if(seguro.length){
    const cab=document.createElement("div"); cab.className="rec-titulo";
    const badge=document.createElement("span"); badge.className="badge vaciar"; badge.textContent=TR("seguro");
    cab.appendChild(badge); cab.appendChild(document.createTextNode(TR("vaciar_con_casillas_de_verificacion")));
    t.appendChild(cab);
    const barraSel=document.createElement("div"); barraSel.className="barra-seleccion";
    const lbl=document.createElement("label"); lbl.className="sel-todo";
    const chkTodo=document.createElement("input"); chkTodo.type="checkbox"; chkTodo.id="chkTodo";
    chkTodo.addEventListener("change",()=>{ SEL.clear(); if(chkTodo.checked)for(const r of seguro)if(!r.proceso_abierto&&!r.requiere_admin&&!r.opt_in)SEL.add(r.indice); document.querySelectorAll(".chk-seguro").forEach(c=>{c.checked=chkTodo.checked&&c.dataset.procesoAbierto!=="1"&&c.dataset.requiereAdmin!=="1"&&c.dataset.optIn!=="1";}); actualizarBarra(); });
    lbl.appendChild(chkTodo); lbl.appendChild(document.createTextNode(TR("seleccionar_todo"))); barraSel.appendChild(lbl);
    const info=document.createElement("span"); info.className="subtitulo"; info.id="selInfo"; barraSel.appendChild(info);
    t.appendChild(barraSel);
    // v1.2: agrupado visual por subcategoría con subtítulo compacto y
    // conteo/tamaño por grupo. Las casillas, los badges de proceso en
    // ejecución y el botón «Limpiar este» se conservan tal cual.
    const grupos=new Map();
    for(const r of seguro){
      const k=r.subcategoria||"sistema";
      if(!grupos.has(k))grupos.set(k,[]);
      grupos.get(k).push(r);
    }
    const orden=SUBCATS.filter(([k])=>grupos.has(k))
      .concat([...grupos.keys()].filter(k=>!SUBCATS.some(([s])=>s===k)).map(k=>[k,k]));
    for(const [clave,etiqueta] of orden){
      const items=grupos.get(clave);
      const bytesG=items.reduce((a,r)=>a+r.bytes,0);
      const cabg=document.createElement("div");
      cabg.className="subcat-titulo"; cabg.dataset.subcategoria=clave;
      cabg.textContent=SUBCAT_TXT(clave,etiqueta)+" ("+items.length+") \u00b7 "+fmtBytes(bytesG);
      t.appendChild(cabg);
      for(const r of items){
        const f=filaExpandible(LIMPIEZA_NOM_TXT(r.nombre),r.ruta||TR("papelera_del_sistema"),r.bytes,r.ruta||"",null);
        const chk=document.createElement("input"); chk.type="checkbox"; chk.className="chk-seguro";
        chk.checked=SEL.has(r.indice);
        if(r.requiere_admin)chk.disabled=true;
        if(r.proceso_abierto)chk.dataset.procesoAbierto="1";
        if(r.requiere_admin)chk.dataset.requiereAdmin="1";
        // v2.2 lote 9: opt-in (gpu/desarrollo/gaming): «Seleccionar todo» no
        // los marca; el usuario los activa manualmente y llevan insignia.
        if(r.opt_in)chk.dataset.optIn="1";
        chk.addEventListener("change",()=>{ if(chk.checked)SEL.add(r.indice);else SEL.delete(r.indice); actualizarBarra(); });
        // Columna fija a la izquierda (antes del título): el badge de aviso de
        // proceso, que va a la derecha junto al tamaño, no desplaza el checkbox.
        f.querySelector(".fila-cab").insertBefore(Object.assign(document.createElement("span"),{className:"chk-contenedor"}),f.querySelector(".fila-info"));
        f.querySelector(".chk-contenedor").appendChild(chk);
        if(r.proceso_abierto&&r.proceso){
          const av=document.createElement("span"); av.className="aviso-proceso";
          av.textContent=TR("k")+r.proceso+TR("en_ejecucion_cierralo_antes_de_limpiar");
          av.title=TR("la_app_debe_cerrarse_antes_de_limpiar_su_cache_s");
          f.querySelector(".fila-cab").insertBefore(av,f.querySelector(".fila-tam"));
        }
        const panel=f.querySelector(".panel");
        if(r.requiere_admin){
          const bm=document.createElement("span"); bm.className="badge admin admin-badge"; bm.textContent=TR("requiere_administrador");
          bm.title=TR("se_necesita_ejecutar_la_app_como_administrador_p");
          f.querySelector(".fila-cab").insertBefore(bm,f.querySelector(".fila-tam"));
          const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px"; nota.textContent=TR("requiere_administrador_para_vaciarse");
          panel.appendChild(nota);
        }else{
          const bLimpiar=document.createElement("button"); bLimpiar.className="btn btn-mini"; bLimpiar.textContent=TR("limpiar_este");
          bLimpiar.addEventListener("click",()=>{ bLimpiar.disabled=true; bLimpiar.textContent=TR("limpiando"); ejecutarLimpieza([r.indice],(res2)=>{bLimpiar.remove();}); });
          panel.appendChild(bLimpiar);
        }
        // v2.2 lote 9: insignia discreta «Opt-in» (badge apagado, junto al
        // badge de admin): se vacía solo si el usuario la activa a mano.
        if(r.opt_in){
          const bo=document.createElement("span"); bo.className="badge admin"; bo.textContent=TR("opt_in");
          bo.title=TR("opt_in_tooltip");
          f.querySelector(".fila-cab").insertBefore(bo,f.querySelector(".fila-tam"));
        }
        t.appendChild(f);
      }
    }
    const pie=document.createElement("div"); pie.className="barra-seleccion";
    const btnVaciar=$("btnVaciarSel")||null; void btnVaciar;
    const bVS=document.createElement("button"); bVS.id="btnVaciarSel"; bVS.className="btn primario";
    bVS.addEventListener("click",abrirModal);
    pie.appendChild(bVS); t.appendChild(pie);
  }
  if(cuidado.length){
    const cab=document.createElement("div"); cab.className="rec-titulo";
    const badge=document.createElement("span"); badge.className="badge revisar"; badge.textContent=TR("cuidado");
    cab.appendChild(badge); cab.appendChild(document.createTextNode(TR("solo_informativa_no_se_borra_directamente_con_se")));
    t.appendChild(cab);
    for(const r of cuidado){
      const f=filaExpandible(LIMPIEZA_NOM_TXT(r.nombre),r.ruta||"",r.bytes,r.ruta||"",null);
      const panel=f.querySelector(".panel");
      if(r.no_borrar){
        const bs=document.createElement("span"); bs.className="badge sistema"; bs.textContent=TR("sistema_no_borrar");
        bs.title=TR("archivo_critico_de_windows_pagefile_hiberfil_swa");
        const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px";
        nota.textContent=TR("archivo_critico_de_windows_solo_informativo_no_s");
        f.querySelector(".fila-cab").insertBefore(bs,f.querySelector(".fila-tam"));
        panel.appendChild(nota);
      }else{
        const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px";
        nota.textContent=r.tipo==="archivo"?TR("se_borra_el_archivo_suelto"):TR("se_vacia_el_contenido_de_la_carpeta");
        const bLimpiar=document.createElement("button"); bLimpiar.className="btn btn-mini"; bLimpiar.textContent=TR("limpiar_este");
        bLimpiar.addEventListener("click",()=>{ bLimpiar.disabled=true; bLimpiar.textContent=TR("limpiando"); ejecutarLimpieza([r.indice],null); });
        panel.appendChild(nota); panel.appendChild(bLimpiar);
        if(r.proceso_abierto&&r.proceso){
          const av=document.createElement("span"); av.className="aviso-proceso";
          av.textContent=TR("k")+r.proceso+TR("en_ejecucion_cierralo_antes_de_limpiar");
          av.title=TR("la_app_debe_cerrarse_antes_de_limpiar_su_cache_s");
          panel.appendChild(av);
        }
      }
      t.appendChild(f);
    }
  }
  $("contenido").appendChild(t);
  actualizarBarra();
  renderIaCard();
  renderInstaladoresCard();
}
// ---- Auditor de modelos IA (.gguf / .safetensors) (v1.2) --------------------
// Estrictamente informativo: el análisis consulta GET
// /api/limpieza/auditor_ia y el envío a la Papelera de archivos concretos
// pasa por POST /api/limpieza/papelera_archivo (SHFileOperationW con
// FOF_ALLOWUNDO: todo queda recuperable; nunca hay borrado permanente).
const IA={estado:null,cargando:false,msg:null};
function renderIaCard(){
  const cont=$("contenido");
  const t=tarjeta(TR("auditor_de_modelos_ia_gguf_safetensors"),TR("ia_auditor_sub"));
  t.id="iaCard";
  const barra=document.createElement("div"); barra.className="barra-seleccion";
  const btn=document.createElement("button"); btn.className="btn primario"; btn.id="btnAnalizarIa";
  btn.textContent=IA.estado?TR("volver_a_analizar"):TR("analizar_modelos");
  btn.addEventListener("click",()=>analizarIa(btn));
  barra.appendChild(btn);
  const info=document.createElement("span"); info.className="subtitulo"; info.id="iaInfo"; info.style.marginBottom="0";
  barra.appendChild(info);
  t.appendChild(barra);
  const zona=document.createElement("div"); zona.id="iaResultado";
  t.appendChild(zona);
  cont.appendChild(t);
  renderIaResultado();
}
async function analizarIa(btn){
  if(IA.cargando)return;
  IA.cargando=true; btn.disabled=true; btn.textContent=TR("analizando");
  try{
    const r=await apiGet("/api/limpieza/auditor_ia",120000);
    IA.estado=(r&&r.ok!==false)?r:null;
    IA.msg=null;
  }catch(err){
    IA.estado=null;
    IA.msg=TR("error_al_analizar_los_modelos")+(err&&err.message?err.message:String(err));
  }finally{ IA.cargando=false; btn.disabled=false; btn.textContent=TR("volver_a_analizar"); }
  renderIaResultado();
}
// Sección de hallazgos del auditor: filas con nombre/detalle, tamaño y los
// dos botones seguros («Abrir ubicación» y «Enviar a Papelera» con
// confirmación explícita).
function iaSeccion(titulo,filas){
  const s=document.createElement("div"); s.className="ia-seccion"; s.dataset.seccion=titulo;
  const cab=document.createElement("div"); cab.className="rec-titulo"; cab.textContent=titulo;
  s.appendChild(cab);
  for(const f of filas){
    const fila=document.createElement("div"); fila.className="ia-fila";
    const info=document.createElement("div"); info.className="ia-fila-info";
    const nom=document.createElement("div"); nom.className="ia-fila-nom"; nom.textContent=f.nombre;
    const sub=document.createElement("div"); sub.className="ia-fila-sub"; sub.textContent=f.sub||"";
    info.appendChild(nom); info.appendChild(sub);
    const tam=document.createElement("div"); tam.className="ia-fila-tam"; tam.textContent=fmtBytes(f.bytes);
    const btnAbrir=document.createElement("button"); btnAbrir.className="btn btn-mini"; btnAbrir.textContent=TR("abrir_ubicacion");
    btnAbrir.addEventListener("click",()=>{ api("/api/open_location",{path:f.ruta}).catch(()=>{}); });
    const rutas=f.archivos&&f.archivos.length?f.archivos:[f.ruta];
    const btnPapelera=document.createElement("button"); btnPapelera.className="btn btn-mini"; btnPapelera.textContent=TR("enviar_a_papelera");
    btnPapelera.addEventListener("click",()=>iaEnviarPapelera(rutas,btnPapelera));
    fila.appendChild(info); fila.appendChild(tam); fila.appendChild(btnAbrir); fila.appendChild(btnPapelera);
    s.appendChild(fila);
  }
  return s;
}
function iaPad5(n){ return String(n).padStart(5,"0"); }
function renderIaResultado(){
  const zona=$("iaResultado"); if(!zona)return;
  zona.innerHTML="";
  const e=IA.estado;
  if(IA.msg){
    const m=document.createElement("div"); m.className="alm-error"; m.textContent=IA.msg;
    zona.appendChild(m);
  }
  if(!e){
    const v=document.createElement("div"); v.className="vacio"; v.style.padding="24px 10px";
    v.textContent=TR("aun_no_hay_analisis_pulsa_analizar_modelos_para");
    zona.appendChild(v);
    return;
  }
  const inc=e.incompletos||[],sh=e.shards_huerfanos||[],cu=e.cuantizaciones_multiples||[];
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  resumen.textContent=fmtNum(e.total_modelos||0)+TRP("modelo_s",e.total_modelos||0)+fmtBytes(e.tamano_total||0)+" \u00b7 "+inc.length+TRP("incompleto_s",inc.length)+sh.length+TRP("shard_s_huerfano_s",sh.length)+cu.length+TRP("grupo_s_con_cuantizaciones_multiples",cu.length);
  zona.appendChild(resumen);
  if(!inc.length&&!sh.length&&!cu.length){
    const ok=document.createElement("div"); ok.className="aviso-limpieza";
    ok.textContent=TR("sin_hallazgos_no_se_detectaron_descargas_incompl");
    zona.appendChild(ok);
    return;
  }
  if(inc.length){
    zona.appendChild(iaSeccion(TR("descargas_incompletas"),inc.map(f=>({
      nombre:f.nombre,sub:f.ruta,bytes:f.bytes,ruta:f.ruta}))));
  }
  if(sh.length){
    zona.appendChild(iaSeccion(TR("shards_huerfanos"),sh.map(g=>({
      nombre:g.modelo+TR("faltan_las_partes")+g.faltan.map(iaPad5).join(", ")+TR("of_sep")+iaPad5(g.total_partes),
      sub:g.carpeta,bytes:g.bytes,ruta:g.carpeta,archivos:g.archivos||[]}))));
  }
  if(cu.length){
    zona.appendChild(iaSeccion(TR("cuantizaciones_multiples_del_mismo_modelo"),cu.map(g=>({
      nombre:g.modelo,sub:TR("variantes_pfx")+g.variantes.join(", "),
      bytes:g.bytes,ruta:(g.archivos[0]||{}).ruta||"",
      archivos:(g.archivos||[]).map(a=>a.ruta)}))));
  }
}
async function iaEnviarPapelera(rutas,btn){
  if(!rutas||!rutas.length||!btn)return;
  const mensaje=TR("enviar_pfx")+rutas.length+TRP("archivo_s_a_la_papelera_de_reciclaje_quedaran_re",rutas.length);
  if(window.confirm&&!window.confirm(mensaje))return;
  btn.disabled=true; btn.textContent=TR("enviando");
  try{
    const r=await api("/api/limpieza/papelera_archivo",{rutas:rutas});
    if(r.ok){ IA.msg=TR("enviado_a_la_papelera")+fmtNum(r.movidas||0)+TRP("archivo_s_recuperables",r.movidas||0); }
    else throw new Error(r.error||TR("fallo_desconocido"));
  }catch(err){
    IA.msg=TR("error_al_enviar_a_la_papelera")+(err&&err.message?err.message:String(err));
  }
  renderIaResultado();
}
// ---- Instaladores olvidados en Descargas (v1.6.0) ---------------------------
// Categoría informativa/segura: .exe/.msi con más de 30 días en
// %USERPROFILE%\Downloads (GET /api/limpieza/instaladores_olvidados). El
// envío es SOLO a la Papelera vía POST /api/limpieza/papelera_archivo tras
// confirmación explícita (recuperable; nunca borrado permanente).
const INST_OLV={estado:null,cargando:false,msg:null};
function renderInstaladoresCard(){
  const cont=$("contenido");
  const t=tarjeta(TR("instaladores_olvidados_en_descargas"),TR("exe_msi_con_mas_de_30_dias_solo_informativo_envi"));
  t.id="instaladoresOlvidadosCard";
  const barra=document.createElement("div"); barra.className="barra-seleccion";
  const btn=document.createElement("button"); btn.className="btn primario"; btn.id="btnAnalizarInstaladores";
  btn.textContent=INST_OLV.estado?TR("volver_a_buscar"):TR("buscar_instaladores_antiguos");
  btn.addEventListener("click",()=>analizarInstaladores(btn));
  barra.appendChild(btn);
  const info=document.createElement("span"); info.className="subtitulo"; info.style.marginBottom="0";
  if(INST_OLV.estado){
    info.textContent=fmtNum(INST_OLV.estado.total||0)+TRP("archivos_punto",INST_OLV.estado.total||0)+fmtBytes(INST_OLV.estado.total_bytes||0);
  }
  barra.appendChild(info);
  t.appendChild(barra);
  const zona=document.createElement("div"); zona.id="instaladoresResultado";
  t.appendChild(zona);
  cont.appendChild(t);
  renderInstaladoresResultado();
}
async function analizarInstaladores(btn){
  if(INST_OLV.cargando)return;
  INST_OLV.cargando=true; btn.disabled=true; btn.textContent=TR("buscando");
  try{
    const r=await apiGet("/api/limpieza/instaladores_olvidados");
    INST_OLV.estado=(r&&r.ok!==false)?r:{items:[],total:0,total_bytes:0};
    INST_OLV.msg=null;
  }catch(err){
    INST_OLV.estado=null;
    INST_OLV.msg=TR("error_al_buscar_instaladores")+(err&&err.message?err.message:String(err));
  }finally{ INST_OLV.cargando=false; btn.disabled=false; btn.textContent=TR("volver_a_buscar"); }
  renderInstaladoresResultado();
}
function renderInstaladoresResultado(){
  const zona=$("instaladoresResultado"); if(!zona)return;
  zona.innerHTML="";
  if(INST_OLV.msg){
    const m=document.createElement("div"); m.className="alm-error"; m.textContent=INST_OLV.msg;
    zona.appendChild(m);
  }
  const e=INST_OLV.estado;
  if(!e){
    const v=document.createElement("div"); v.className="vacio"; v.style.padding="16px 10px";
    v.textContent=TR("aun_no_hay_busqueda_pulsa_buscar_instaladores_an");
    zona.appendChild(v);
    return;
  }
  const items=Array.isArray(e.items)?e.items:[];
  if(!items.length){
    const ok=document.createElement("div"); ok.className="aviso-limpieza";
    ok.textContent=TR("sin_hallazgos_no_hay_instaladores_antiguos_en_de");
    zona.appendChild(ok);
    return;
  }
  for(const it of items){
    const fila=document.createElement("div"); fila.className="ia-fila";
    const info=document.createElement("div"); info.className="ia-fila-info";
    const nom=document.createElement("div"); nom.className="ia-fila-nom"; nom.textContent=it.nombre;
    const sub=document.createElement("div"); sub.className="ia-fila-sub";
    sub.textContent=(it.ruta||"")+" \u2014 "+(it.dias!=null?it.dias+TR("dias"):TR("antiguedad"));
    info.appendChild(nom); info.appendChild(sub);
    const tam=document.createElement("div"); tam.className="ia-fila-tam"; tam.textContent=fmtBytes(it.bytes||0);
    const btnPapelera=document.createElement("button"); btnPapelera.className="btn btn-mini"; btnPapelera.textContent=TR("enviar_a_papelera");
    btnPapelera.addEventListener("click",()=>instaladoresEnviarPapelera([it.ruta],btnPapelera));
    fila.appendChild(info); fila.appendChild(tam); fila.appendChild(btnPapelera);
    zona.appendChild(fila);
  }
}
async function instaladoresEnviarPapelera(rutas,btn){
  if(!rutas||!rutas.length||!btn)return;
  const mensaje=TR("enviar_pfx")+rutas.length+TRP("instalador_es_antiguo_s_a_la_papelera_de_recicla",rutas.length);
  if(window.confirm&&!window.confirm(mensaje))return;
  btn.disabled=true; btn.textContent=TR("enviando");
  try{
    const r=await api("/api/limpieza/papelera_archivo",{rutas:rutas});
    if(r.ok){ INST_OLV.msg=TR("enviado_a_la_papelera")+fmtNum(r.movidas||0)+TRP("archivo_s_recuperables",r.movidas||0); }
    else throw new Error(r.error||TR("fallo_desconocido"));
  }catch(err){
    INST_OLV.msg=TR("error_al_enviar_a_la_papelera")+(err&&err.message?err.message:String(err));
  }
  INST_OLV.estado=null;   // la lista queda obsoleta tras el env\u00edo
  renderInstaladoresResultado();
}
