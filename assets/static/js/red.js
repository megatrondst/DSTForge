"use strict";
// DSTForge — pestaña Red (Wi-Fi, adaptador, DNS, puertos TCP, IP pública, tracert y estabilidad).
// ---- Pestaña Red -----------------------------------------------------------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
const RED={info:null,admin:false,cargando:false,benchmark:null,estabilidad:null,aviso:null,avisoAcciones:null,ocupado:false,
  // v1.6.0: señal Wi-Fi del adaptador activo (solo se muestra con conectado=true).
  wifi:null,wifiCargando:false,
  // v1.3.1: DNS personalizado del benchmark, puertos TCP por proceso, IP
  // pública y traza rápida (tracert). «filtroPuertos» arranca en «listen»
  // (Escuchando) para ir directo al grano; el resto de controles se
  // persisten entre re-renderizados igual que los de abajo.
  dnsPersonalizado:"",puertos:null,puertosCargando:false,filtroPuertos:"listen",busquedaPuertos:"",avisoPuertos:null,
  ip:null,ipCargando:false,avisoIp:null,hostTracert:"",tracert:null,tracertCargando:false,avisoTracert:null,
  // Controles persistidos: al re-renderizar (benchmark/estabilidad/acciones) los
  // <select>/<input> conservan el valor elegido por el usuario en vez de volver
  // a su valor por defecto.
  rondas:"3",host:"1.1.1.1",pings:"15"};
// Proveedores públicos ofrecidos en la columna «Acción» de la tabla DNS.
const DNS_PROVEEDORES=[
  {nombre:"Cloudflare",primario:"1.1.1.1",secundario:"1.0.0.1"},
  {nombre:"Google",primario:"8.8.8.8",secundario:"8.8.4.4"},
  {nombre:"Quad9",primario:"9.9.9.9",secundario:"149.112.112.112"},
  {nombre:"OpenDNS",primario:"208.67.222.222",secundario:"208.67.220.220"}
];
// Deshabilita/habilita todos los controles de la pestaña Red (benchmark,
// estabilidad y acciones) para evitar ejecuciones simultáneas.
function redBloquearUI(bloquear){
  RED.ocupado=!!bloquear;
  document.querySelectorAll("#contenido .btn, #contenido select, #contenido input").forEach(el=>{
    if(bloquear){ el.dataset.redPrevDisabled=el.disabled?"1":"0"; el.disabled=true; }
    else if(el.dataset.redPrevDisabled!==undefined){ el.disabled=el.dataset.redPrevDisabled==="1"; delete el.dataset.redPrevDisabled; }
  });
}
function renderRed(){
  const cont=$("contenido");
  // v1.4.1: sin tarjeta contenedora exterior. Cada sección se pinta como una
  // tarjeta independiente directamente en #contenido (mismo patrón que las
  // pestañas «Sistema», «Actualizaciones» y «Ajustes»).
  renderRedInfo(cont);
  renderRedWifi(cont);
  renderRedDns(cont);
  renderRedPuertos(cont);
  renderRedIpTracert(cont);
  renderRedAcciones(cont);
  renderRedEstabilidad(cont);
  // Carga automática de «Conexión actual» al abrir la pestaña (una sola vez por
  // sesión de pestaña: si ya hay datos no se repite la consulta). Lo mismo
  // aplica a «Puertos TCP» (v1.3.1): la tabla se rellena sola al entrar.
  if(!RED.info&&!RED.cargando)cargarRedInfo();
  if(!RED.wifi&&!RED.wifiCargando)cargarRedWifi();
  if(!RED.puertos&&!RED.puertosCargando)cargarRedPuertos();
}
// v1.6.0: tarjeta discreta de señal Wi-Fi. Solo se pinta cuando el adaptador
// está conectado (GET /api/red/wifi → {"conectado": true}); en PCs sin Wi-Fi
// o con la interfaz apagada no se añade nada a la pestaña.
async function cargarRedWifi(){
  if(RED.wifiCargando)return;
  RED.wifiCargando=true;
  try{
    const r=await apiGet("/api/red/wifi");
    RED.wifi=(r&&r.wifi&&typeof r.wifi==="object")?r.wifi:null;
  }catch(err){
    RED.wifi=null;
  }finally{
    RED.wifiCargando=false;
    if(TAB==="red")renderTabs();
  }
}
function renderRedWifi(cont){
  const w=RED.wifi;
  if(!w||!w.conectado)return;
  const t=tarjeta(TR("senal_wi_fi"),TR("adaptador_inalambrico_activo_netsh_wlan_show_int"));
  t.id="tarjetaRedWifi";
  const g=document.createElement("div"); g.className="metricas";
  const filas=[
    ["Red (SSID)",w.ssid||"—"],
    [TR("senal"),(w.senal_pct!=null?w.senal_pct+"%":"—")],
    [TR("red_banda"),w.banda||"—"],
    [TR("red_canal"),(w.canal!=null?String(w.canal):"—")],
    [TR("recepcion"),(w.velocidad_rx_mbps!=null?w.velocidad_rx_mbps+" Mbit/s":"—")],
    [TR("transmision"),(w.velocidad_tx_mbps!=null?w.velocidad_tx_mbps+" Mbit/s":"—")]];
  for(const [etiqueta,valor] of filas){
    const c=document.createElement("div"); c.className="metrica";
    const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
    const e=document.createElement("div"); e.className="etiqueta"; e.textContent=etiqueta;
    c.appendChild(v); c.appendChild(e); g.appendChild(c);
  }
  t.appendChild(g);
  cont.appendChild(t);
}
function dnsOrigenTxt(v){
  if(v==="Estático")return TR("dns_origen_estatico");
  if(v==="Estático (manual)")return TR("dns_origen_estatico_manual");
  return v||"";
}
function renderRedInfo(cont){
  const t=tarjeta(TR("conexion_actual"),TR("red_info_sub"));
  const info=RED.info;
  const cab=document.createElement("div"); cab.className="red-cab-tarjeta";
  cab.appendChild(t.querySelector("h2"));
  const b=document.createElement("button"); b.className="btn btn-mini"; b.textContent=TR("actualizar");
  b.addEventListener("click",()=>cargarRedInfo());
  cab.appendChild(b);
  t.insertBefore(cab,t.firstChild);
  if(RED.cargando){
    const p=document.createElement("div"); p.className="subtitulo"; p.textContent=TR("consultando_el_adaptador_activo");
    t.appendChild(p);
  }else if(!info){
    const p=document.createElement("div"); p.className="subtitulo"; p.textContent=TR("sin_datos_del_adaptador");
    t.appendChild(p);
  }else if(info.error&&!info.ip){
    const p=document.createElement("div"); p.className="subtitulo"; p.textContent=TR("no_se_pudo_leer_la_configuracion")+info.error;
    t.appendChild(p);
  }else{
    const g=document.createElement("div"); g.className="metricas";
    const filas=[[TR("interfaz"),info.nombre||"—"],[TR("adaptador"),info.descripcion||"—"],[TR("direccion_ip"),info.ip||"—"],[TR("mascara_de_subred"),info.mascara||"—"],[TR("puerta_enlace"),info.gateway||"—"],[TR("servidores_dns"),(info.dns||[]).join(", ")||"—"],[TR("velocidad_del_enlace"),info.velocidad||"—"],info.dns_origen?[TR("origen_dns"),dnsOrigenTxt(info.dns_origen)]:[TR("estado"),info.estado||TR("conectado")]];
    for(const [etiqueta,valor] of filas){
      const c=document.createElement("div"); c.className="metrica";
      const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
      const e=document.createElement("div"); e.className="etiqueta"; e.textContent=etiqueta;
      c.appendChild(v); c.appendChild(e); g.appendChild(c);
    }
    t.appendChild(g);
    if(!RED.admin){
      const nota=document.createElement("div"); nota.className="subtitulo"; nota.textContent=TR("sin_privilegios_de_administrador_las_acciones_qu");
      t.appendChild(nota);
    }
  }
  cont.appendChild(t);
}
async function cargarRedInfo(){
  RED.cargando=true; renderTabs();
  try{
    const r=await apiGet("/api/red/info");
    RED.info=r.info;
    // v2.0.x: el backend devuelve «admin» en la raíz Y dentro de info; se
    // lee con respaldo mutuo para que jamás se muestre el aviso de
    // privilegios estando DSTForge elevado (antes leía solo r.admin, que
    // el backend no incluía en la raíz → false siempre).
    RED.admin=(r.admin!=null)?!!r.admin:!!(r.info&&r.info.admin);
  }catch(err){
    RED.info={error:String(err&&err.message?err.message:err)};
  }finally{ RED.cargando=false; renderTabs(); }
}
// Lanza el benchmark de DNS: número de rondas del <select> y DNS
// personalizado opcional (v1.3.1, persiste en RED). Función separada del
// botón para poder probarla directamente (mismo patrón que el resto de
// acciones de la pestaña).
async function medirDns(sel){
  redBloquearUI(true);
  try{
    let url="/api/red/dns?rondas="+encodeURIComponent(sel.value);
    const pers=String(RED.dnsPersonalizado||"").trim();
    if(pers)url+="&dns_personalizado="+encodeURIComponent(pers);
    const r=await apiGet(url);
    RED.benchmark=r.benchmark;
  }catch(err){
    RED.benchmark=null; RED.aviso=TR("error_en_el_benchmark")+(err&&err.message?err.message:String(err));
  }finally{ redBloquearUI(false); }
  renderTabs();
}
function renderRedDns(cont){
  const t=tarjeta(TR("benchmark_de_dns"),TR("consulta_dns_real_udp_al_puerto_53_de_www_google"));
  const fila=document.createElement("div"); fila.className="barra-seleccion red-ctrl";
  const lblRondas=document.createElement("label"); lblRondas.className="red-ctrl-lbl"; lblRondas.textContent=TR("rondas_lbl"); lblRondas.htmlFor="redRondas";
  const sel=document.createElement("select"); sel.id="redRondas"; sel.className="red-ctrl-sel";
  for(const n of [1,3,5,10]){ const o=document.createElement("option"); o.value=String(n); o.textContent=n+" "+TR("ronda")+(n>1?"s":""); sel.appendChild(o); }
  sel.value=RED.rondas;
  sel.addEventListener("change",()=>{RED.rondas=sel.value;});
  // v1.3.1: DNS personalizado opcional (IPv4 canónica). Se mide junto a los
  // proveedores predefinidos; el backend lo valida con ipaddress y responde
  // 400 si la dirección no es válida (el catch de abajo lo muestra como aviso).
  const lblPers=document.createElement("label"); lblPers.className="red-ctrl-lbl"; lblPers.textContent=TR("red_dns_personalizado_lbl"); lblPers.htmlFor="redDnsPersonalizado";
  const inpPers=document.createElement("input"); inpPers.id="redDnsPersonalizado"; inpPers.className="red-ctrl-text"; inpPers.type="text"; inpPers.placeholder="94.140.14.14"; inpPers.value=RED.dnsPersonalizado||"";
  inpPers.addEventListener("change",()=>{RED.dnsPersonalizado=inpPers.value.trim();});
  const b=document.createElement("button"); b.id="btnBenchmark"; b.className="btn primario"; b.textContent=TR("red_medir_dns");
  b.addEventListener("click",async()=>{ b.disabled=true; b.textContent=TR("red_midiendo"); await medirDns(sel); });
  fila.appendChild(lblRondas); fila.appendChild(sel); fila.appendChild(lblPers); fila.appendChild(inpPers); fila.appendChild(b); t.appendChild(fila);
  const bm=RED.benchmark;
  if(bm&&bm.resultados&&bm.resultados.length){
    const dnsActivo=((RED.info&&RED.info.dns)||[])[0]||"";
    const tabla=document.createElement("table"); tabla.className="tabla-dns";
    const thead=document.createElement("thead");
    const hrow=document.createElement("tr");
    for(const c of [TR("servidor"),"DNS",TR("media"),TR("min"),TR("max"),TR("muestras"),TR("errores"),TR("accion")]){
      const h=document.createElement("th"); h.textContent=c;
      if([TR("media"),TR("min"),TR("max"),TR("muestras"),TR("errores")].includes(c))h.className="num";
      if(c===TR("accion"))h.className="th-accion";
      hrow.appendChild(h);
    }
    thead.appendChild(hrow); tabla.appendChild(thead);
    const tbody=document.createElement("tbody");
    for(const r of bm.resultados){
      const tr=document.createElement("tr");
      const tdNom=document.createElement("td"); tdNom.className="td-nombre";
      const tx=document.createElement("span"); tx.textContent=r.nombre; tdNom.appendChild(tx);
      if(r.rapido){const bg=document.createElement("span");bg.className="dns-badge rapido";bg.textContent=TR("mas_rapido");bg.title=TR("servidor_con_menor_latencia_media_en_este_benchm");tdNom.appendChild(bg);}
      if(dnsActivo&&r.dns===dnsActivo){const ba=document.createElement("span");ba.className="dns-badge actual";ba.textContent=TR("actual");ba.title=TR("coincide_con_el_servidor_dns_configurado_ahora_e");tdNom.appendChild(ba);}
      tr.appendChild(tdNom);
      const celda=(v,suf,cls)=>{const d=document.createElement("td");if(cls)d.className=cls;d.textContent=(v==null?"—":v)+(suf||"");tr.appendChild(d);};
      const ms=(v)=>v==null?"—":Number(v).toFixed(1)+" ms";
      const tdDns=document.createElement("td"); tdDns.className="td-dns";
      const prim=document.createElement("span"); prim.textContent=r.dns; tdDns.appendChild(prim);
      const provDns=DNS_PROVEEDORES.find(p=>p.primario===r.dns);
      if(provDns&&provDns.secundario){
        const sec=document.createElement("span"); sec.className="dns-sec"; sec.textContent=" / "+provDns.secundario;
        sec.title=TR("dns_secundario_que_se_aplicara_con_aplicar");
        tdDns.appendChild(sec);
      }
      tr.appendChild(tdDns);
      celda(ms(r.promedio),"","num");
      celda(ms(r.min),"","num");
      celda(ms(r.max),"","num");
      celda(r.muestras,"","num");
      celda(r.errores,"","num");
      const tdAcc=document.createElement("td"); tdAcc.className="td-accion";
      const prov=DNS_PROVEEDORES.find(p=>p.primario===r.dns);
      if(prov){
        const bp=document.createElement("button"); bp.className="btn btn-mini"; bp.textContent=TR("aplicar");
        bp.title="Aplica "+prov.primario+" (preferido) y "+prov.secundario+TR("alternativo_al_adaptador_activo");
        bp.addEventListener("click",async()=>{
          if(!window.confirm(TR("se_aplicara_el_dns")+prov.primario+" / "+prov.secundario+" ("+prov.nombre+TR("al_adaptador_activo_la_configuracion_de_red_camb")))return;
          await aplicarDns(prov.primario,prov.secundario,bp);
        });
        tdAcc.appendChild(bp);
      }else{
        const nota=document.createElement("span"); nota.className="subtitulo"; nota.textContent="—"; tdAcc.appendChild(nota);
      }
      tr.appendChild(tdAcc);
      tbody.appendChild(tr);
    }
    tabla.appendChild(tbody); t.appendChild(tabla);
    const mejor=bm.resultados.find(r=>r.rapido);
    if(mejor){
      const nota=document.createElement("div"); nota.className="subtitulo";
      nota.textContent=TR("dns_mas_rapido")+mejor.nombre+" ("+mejor.dns+TR("con")+mejor.promedio+TR("ms_de_media_en")+bm.rondas+TRP("rounds_suffix",bm.rondas);
      t.appendChild(nota);
    }
  }
  // Controles de cambio/restauración de DNS (antes vivían en «Limpieza rápida»).
  const filaDns=document.createElement("div"); filaDns.className="barra-seleccion red-dns-pie";
  const bRestaurar=document.createElement("button"); bRestaurar.className="btn btn-mini"; bRestaurar.textContent=TR("restaurar_dns_automatico_dhcp");
  bRestaurar.addEventListener("click",async()=>{
    bRestaurar.disabled=true; bRestaurar.textContent=TR("restaurando");
    redBloquearUI(true);
    try{
      const r=await api("/api/red/dns_restaurar",{adaptador:(RED.info&&RED.info.nombre)||""});
      RED.aviso=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
      await cargarRedInfo();
    }catch(err){ RED.aviso=TR("error")+(err&&err.message?err.message:String(err)); }
    finally{ redBloquearUI(false); }
    renderTabs();
  });
  filaDns.appendChild(bRestaurar); t.appendChild(filaDns);
  const estado=document.createElement("div"); estado.id="redDnsEstado"; estado.className="red-estado"+(RED.aviso?"":" oculto");
  if(RED.aviso)estado.textContent=RED.aviso;
  t.appendChild(estado);
  cont.appendChild(t);
}
// Aplica un par de DNS (primario + secundario opcional) y recarga la conexión.
async function aplicarDns(primario,secundario,btn){
  if(btn){btn.disabled=true;btn.textContent=TR("aplicando");}
  redBloquearUI(true);
  try{
    const cuerpo={primario,adaptador:(RED.info&&RED.info.nombre)||""};
    if(secundario)cuerpo.secundario=secundario;
    const r=await api("/api/red/dns_aplicar",cuerpo);
    RED.aviso=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarRedInfo();
  }catch(err){ RED.aviso=TR("error")+(err&&err.message?err.message:String(err)); }
  finally{ redBloquearUI(false); }
  renderTabs();
}
// ---- v1.3.1: Puertos TCP y conexiones por proceso --------------------------
// GET /api/red/puertos (Get-NetTCPConnection + Get-Process): qué procesos
// tienen puertos abiertos o en escucha. El filtro rápido por estado (con
// «Escuchando» activo por defecto) y la búsqueda por puerto/proceso/PID
// repintan SOLO el <tbody> (mismo patrón que «inicioBuscador» en la
// pestaña Sistema), de modo que el foco del buscador se conserva intacto.
async function cargarRedPuertos(){
  RED.puertosCargando=true; renderTabs();
  try{
    const r=await apiGet("/api/red/puertos",90000);
    RED.puertos={conexiones:(r&&r.conexiones)||[]};
    RED.avisoPuertos=(r&&r.ok===false)?(r.error||TR("no_se_pudieron_leer_las_conexiones")):null;
  }catch(err){
    RED.puertos=null;
    RED.avisoPuertos=TR("error_al_consultar_los_puertos")+(err&&err.message?err.message:String(err));
  }finally{ RED.puertosCargando=false; renderTabs(); }
}
// Conexiones que pasan el filtro de estado activo y la búsqueda (puerto,
// dirección, estado, PID o proceso — todo se busca en una cadena común).
function redPuertosFiltradas(){
  const f=RED.filtroPuertos||"listen";
  const q=String(RED.busquedaPuertos||"").trim().toLowerCase();
  return ((RED.puertos&&RED.puertos.conexiones)||[]).filter(c=>{
    const est=String(c.estado||"").toLowerCase();
    if(f==="listen"&&est!=="listen")return false;
    if(f==="established"&&est!=="established")return false;
    if(!q)return true;
    const texto=[c.puerto_local,c.direccion_local,c.direccion_remota,
                 c.puerto_remoto,c.estado,c.pid,c.proceso].join(" ").toLowerCase();
    return texto.indexOf(q)>=0;
  });
}
// Badge de estado de una conexión: Listen = azul, Established = verde,
// el resto (TimeWait, CloseWait, ...) = gris tenue.
function redBadgeEstadoPuerto(estado){
  const est=String(estado||"").toLowerCase();
  const b=document.createElement("span");
  b.className="badge "+(est==="listen"?"badge-info":(est==="established"?"badge-ok":"badge-muted"));
  b.textContent=String(estado||"—");
  return b;
}
// Pinta las filas del tbody según el estado actual (filtro + búsqueda).
function redActualizarTbodyPuertos(){
  const tbody=$("redTbodyPuertos");
  if(!tbody)return;
  tbody.innerHTML="";
  const conns=redPuertosFiltradas();
  const total=(RED.puertos&&RED.puertos.conexiones)||[];
  const contador=$("redPuertosContador");
  if(contador)contador.textContent=RED.puertos?(conns.length+TR("of_sep")+total.length+TR("conexiones_suffix")):"";
  if(RED.puertosCargando){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("td_vacio_tracert") + '</td></tr>';
    return;
  }
  if(!RED.puertos){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("td_vacio_conexiones") + '</td></tr>';
    return;
  }
  if(!conns.length){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("td_vacio_filtro") + '</td></tr>';
    return;
  }
  for(const c of conns){
    const tr=document.createElement("tr");
    const tdPuerto=document.createElement("td"); tdPuerto.className="td-puerto"; tdPuerto.textContent=String(c.puerto_local==null?"—":c.puerto_local);
    const tdLocal=document.createElement("td"); tdLocal.className="td-ip"; tdLocal.textContent=c.direccion_local||"—";
    const tdRemoto=document.createElement("td"); tdRemoto.className="td-ip"; tdRemoto.textContent=(c.direccion_remota||"—")+(c.puerto_remoto?":"+c.puerto_remoto:"");
    const tdEstado=document.createElement("td"); tdEstado.appendChild(redBadgeEstadoPuerto(c.estado));
    const tdPid=document.createElement("td"); tdPid.textContent=String(c.pid==null?"—":c.pid);
    const tdProceso=document.createElement("td"); tdProceso.className="td-proceso"; tdProceso.textContent=c.proceso||"—";
    tr.appendChild(tdPuerto);tr.appendChild(tdLocal);tr.appendChild(tdRemoto);
    tr.appendChild(tdEstado);tr.appendChild(tdPid);tr.appendChild(tdProceso);
    tbody.appendChild(tr);
  }
}
// Cambia el filtro rápido (listen | established | todas) actualizando solo
// los chips y el <tbody>: la tarjeta no se repinta y el foco se conserva.
function redCambiarFiltroPuertos(f){
  RED.filtroPuertos=f||"listen";
  document.querySelectorAll("#redFiltrosPuertos .filtro-chip").forEach(ch=>{
    ch.classList.toggle("activo",(ch.dataset.filtro||"listen")===RED.filtroPuertos);
  });
  redActualizarTbodyPuertos();
}
// Actualiza la búsqueda (puerto / proceso / PID) y repinta solo el <tbody>.
function redBuscarPuertos(q){
  RED.busquedaPuertos=String(q==null?"":q);
  redActualizarTbodyPuertos();
}
function renderRedPuertos(cont){
  const t=tarjeta(TR("puertos_tcp_y_conexiones_por_proceso"),TR("puertos_en_escucha_y_conexiones_activas_con_el_p"));
  const cab=document.createElement("div"); cab.className="red-cab-tarjeta";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  izq.appendChild(t.querySelector("h2"));
  const contador=document.createElement("span"); contador.id="redPuertosContador"; contador.className="sistema-contador";
  izq.appendChild(contador);
  const bAct=document.createElement("button"); bAct.id="btnActualizarPuertos"; bAct.className="btn btn-mini"; bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ RED.avisoPuertos=null; cargarRedPuertos(); });
  const der=document.createElement("div"); der.className="sistema-cab-der";
  // Filtros rápidos: Escuchando (activo por defecto) | Establecidas | Todas.
  const chips=document.createElement("div"); chips.id="redFiltrosPuertos"; chips.className="sistema-filtros";
  for(const [valor,etiqueta] of [["listen",TR("escuchando")],["established",TR("establecidas")],["todas",TR("todas")]]){
    const ch=document.createElement("button"); ch.type="button";
    ch.className="filtro-chip"+((RED.filtroPuertos||"listen")===valor?" activo":"");
    ch.dataset.filtro=valor; ch.textContent=etiqueta;
    ch.addEventListener("click",()=>redCambiarFiltroPuertos(ch.dataset.filtro));
    chips.appendChild(ch);
  }
  const buscador=document.createElement("input"); buscador.id="redBusquedaPuertos"; buscador.type="text";
  buscador.placeholder=TR("buscar_puerto_proceso_o_pid"); buscador.value=RED.busquedaPuertos||"";
  buscador.addEventListener("input",()=>redBuscarPuertos(buscador.value));
  der.appendChild(chips); der.appendChild(buscador); der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.insertBefore(cab,t.firstChild);
  if(RED.avisoPuertos){
    const av=document.createElement("div"); av.className="sistema-aviso"; av.textContent=RED.avisoPuertos;
    t.appendChild(av);
  }
  const tabla=document.createElement("table"); tabla.className="tabla-puertos";
  const thead=document.createElement("thead");
  const hrow=document.createElement("tr");
  for(const c of [TR("puerto"),TR("direccion_local"),TR("remoto"),TR("estado"),TR("pid"),TR("proceso")]){
    const h=document.createElement("th"); h.textContent=c; hrow.appendChild(h);
  }
  thead.appendChild(hrow); tabla.appendChild(thead);
  const tbody=document.createElement("tbody"); tbody.id="redTbodyPuertos";
  tabla.appendChild(tbody); t.appendChild(tabla);
  cont.appendChild(t);
  redActualizarTbodyPuertos();
}
// ---- v1.3.1: IP pública y traza rápida (tracert) ---------------------------
// Arriba: «Consultar IP pública» (GET /api/red/ip_publica; sin conexión se
// muestra un aviso discreto, nunca un error). Abajo: campo de host +
// «Trazar ruta» (POST /api/red/tracert) con la salida en bloque
// monoespaciado y botón «Copiar salida».
async function consultarIpPublica(){
  RED.ipCargando=true; RED.avisoIp=null; renderTabs();
  try{
    const r=await apiGet("/api/red/ip_publica",15000);
    RED.ip=(r&&r.ok&&r.ip)?{ip:r.ip}:null;
    RED.avisoIp=(r&&r.ok)?null:(r&&r.error?String(r.error):TR("no_se_pudo_obtener_la_ip_publica"));
  }catch(err){
    RED.ip=null;
    RED.avisoIp=TR("sin_conexion_o_el_servicio_no_respondio")+(err&&err.message?err.message:String(err));
  }finally{ RED.ipCargando=false; renderTabs(); }
}
async function ejecutarTracert(){
  const inp=$("redHostTracert");
  const host=String((inp&&inp.value!=null?inp.value:(RED.hostTracert||""))||"").trim();
  if(!host){
    RED.avisoTracert=TR("escribe_un_host_o_una_ip_para_trazar_la_ruta");
    renderTabs(); return;
  }
  RED.hostTracert=host;
  RED.tracertCargando=true; RED.avisoTracert=null; renderTabs();
  try{
    const r=await api("/api/red/tracert",{host:host});
    RED.tracert=r;
    if(r&&r.ok===false)RED.avisoTracert=String(r.error||TR("la_traza_no_pudo_completarse"));
  }catch(err){
    RED.tracert=null;
    RED.avisoTracert=String(err&&err.message?err.message:err);
  }finally{ RED.tracertCargando=false; renderTabs(); }
}
function renderRedIpTracert(cont){
  const t=tarjeta(TR("ip_publica_y_traza_rapida_tracert"),TR("comprueba_tu_conexion_a_internet_y_la_ruta_hasta"));
  // Fila superior: consulta de IP pública + resultado (o aviso discreto).
  const filaIp=document.createElement("div"); filaIp.className="barra-seleccion red-ctrl";
  const bIp=document.createElement("button"); bIp.id="btnIpPublica"; bIp.className="btn primario";
  bIp.textContent=RED.ipCargando?TR("consultando"):TR("consultar_ip_publica");
  bIp.disabled=!!RED.ipCargando;
  bIp.addEventListener("click",()=>consultarIpPublica());
  filaIp.appendChild(bIp);
  if(RED.ip&&RED.ip.ip){
    const lbl=document.createElement("span"); lbl.className="red-ctrl-lbl"; lbl.textContent=TR("ip_publica_detectada");
    const val=document.createElement("span"); val.id="redIpValor"; val.className="red-ip-valor"; val.textContent=RED.ip.ip;
    filaIp.appendChild(lbl); filaIp.appendChild(val);
  }else if(RED.avisoIp){
    const av=document.createElement("span"); av.id="redIpAviso"; av.className="red-ip-aviso"; av.textContent=RED.avisoIp;
    filaIp.appendChild(av);
  }
  t.appendChild(filaIp);
  // Fila inferior: host + traza corta.
  const filaT=document.createElement("div"); filaT.className="barra-seleccion red-ctrl";
  const lblHost=document.createElement("label"); lblHost.className="red-ctrl-lbl"; lblHost.textContent=TR("host_2"); lblHost.htmlFor="redHostTracert";
  const inpHost=document.createElement("input"); inpHost.id="redHostTracert"; inpHost.className="red-ctrl-text"; inpHost.type="text";
  inpHost.placeholder=TR("k_1_1_1_1_o_cloudflare_com"); inpHost.value=RED.hostTracert||"";
  inpHost.addEventListener("change",()=>{RED.hostTracert=inpHost.value.trim();});
  const bT=document.createElement("button"); bT.id="btnTracert"; bT.className="btn primario";
  bT.textContent=RED.tracertCargando?TR("trazando"):TR("trazar_ruta");
  bT.disabled=!!RED.tracertCargando;
  bT.addEventListener("click",()=>ejecutarTracert());
  filaT.appendChild(lblHost); filaT.appendChild(inpHost); filaT.appendChild(bT);
  t.appendChild(filaT);
  if(RED.tracertCargando){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("trazando_la_ruta_hasta_12_saltos_puede_tardar_un");
    t.appendChild(p);
  }else if(RED.avisoTracert){
    const av=document.createElement("div"); av.id="redTracertAviso"; av.className="red-estado";
    av.textContent=RED.avisoTracert;
    t.appendChild(av);
  }
  if(RED.tracert&&RED.tracert.salida){
    // Bloque monoespaciado con la salida de tracert (misma estética que la
    // salida de SFC/DISM) + botón «Copiar salida» al pie.
    const salida=document.createElement("div"); salida.id="redSalidaTracert";
    salida.className="salida-sistema"; salida.textContent=RED.tracert.salida;
    t.appendChild(salida);
    const pie=document.createElement("div"); pie.className="mant-salida-pie";
    const bCop=document.createElement("button"); bCop.id="btnCopiarTracert"; bCop.className="btn btn-mini"; bCop.textContent=TR("copiar_salida");
    bCop.addEventListener("click",async()=>{
      try{
        await api("/api/copy_clipboard",{texto:RED.tracert.salida});
        bCop.textContent=TR("copiado");
      }catch(e){ /* sin portapapeles disponible: no es crítico */ }
      setTimeout(()=>{bCop.textContent=TR("copiar_salida");},1200);
    });
    pie.appendChild(bCop); t.appendChild(pie);
  }
  cont.appendChild(t);
}
function renderRedAcciones(cont){
  const t=tarjeta(TR("limpieza_rapida_de_red"),TR("acciones_de_diagnostico_y_restablecimiento_requi"));
  const acciones=[["flushdns",TR("limpiar_cache_dns"),"ipconfig /flushdns",null],
                  ["renovar_ip",TR("renovar_ip"),TR("ipconfig_release_y_renew"),TR("la_conexion_se_cortara_temporalmente_durante_uno")],
                  ["winsock",TR("restablecer_winsock"),TR("netsh_winsock_reset_pide_reiniciar"),TR("se_restablece_el_catalogo_winsock_completo_requi")]];
  const g=document.createElement("div"); g.className="red-acciones-grid";
  for(const [clave,titulo,detalle,confirmacion] of acciones){
    const c=document.createElement("div"); c.className="red-accion";
    const h=document.createElement("div"); h.className="red-accion-titulo"; h.textContent=titulo;
    const cmd=document.createElement("div"); cmd.className="red-accion-cmd"; cmd.textContent=detalle;
    const b=document.createElement("button"); b.className="btn btn-mini red-accion-btn"; b.textContent=TR("ejecutar");
    b.addEventListener("click",async()=>{
      if(confirmacion&&!window.confirm(confirmacion+TR("continuar_2")))return;
      b.disabled=true; b.textContent=TR("ejecutando");
      redBloquearUI(true);
      try{
        const r=await api("/api/red/accion",{accion:clave});
        // v2.2 lote 7: el `codigo` estructurado del resultado (accion_desconocida/
        // accion_fallida) se traduce con `be_*`; fallback limpio a `mensaje`.
        RED.avisoAcciones=(r.ok?"✓ ":TR("k"))+(r.resultado&&r.resultado.mensaje?traducirBackend(r.resultado,r.resultado.mensaje):(r.error||TR("sin_mensaje")));
        if(r.resultado&&r.resultado.requiere_reinicio)RED.avisoAcciones+=TR("reinicia_el_equipo_para_aplicar_los_cambios");
        // Tras renovar la IP conviene releer el adaptador (cambia IP/DNS).
        if(clave==="renovar_ip"&&r.ok)await cargarRedInfo();
      }catch(err){
        RED.avisoAcciones=TR("error")+(err&&err.message?err.message:String(err));
      }finally{ redBloquearUI(false); }
      renderTabs();
    });
    c.appendChild(h); c.appendChild(cmd); c.appendChild(b); g.appendChild(c);
  }
  t.appendChild(g);
  // El mensaje de estas acciones vive SOLO en esta tarjeta (RED.avisoAcciones);
  // los de aplicar/restaurar DNS se muestran en «Benchmark de DNS» (RED.aviso).
  const estado=document.createElement("div"); estado.id="redAccionesEstado"; estado.className="red-estado"+(RED.avisoAcciones?"":" oculto");
  if(RED.avisoAcciones)estado.textContent=RED.avisoAcciones;
  t.appendChild(estado);
  cont.appendChild(t);
}
function renderRedEstabilidad(cont){
  const t=tarjeta(TR("prueba_de_estabilidad"),TR("latencia_jitter_y_perdida_de_paquetes_contra_un"));
  const fila=document.createElement("div"); fila.className="barra-seleccion red-ctrl";
  const lblHost=document.createElement("label"); lblHost.className="red-ctrl-lbl"; lblHost.textContent=TR("destino_lbl"); lblHost.htmlFor="redHost";
  const selHost=document.createElement("select"); selHost.id="redHost"; selHost.className="red-ctrl-sel";
  for(const [nom,ip] of [["Cloudflare","1.1.1.1"],["Google","8.8.8.8"],["Puerta de enlace","gateway"]]){
    const o=document.createElement("option"); o.value=ip; o.textContent=nom==="Puerta de enlace"?TR("puerta_enlace"):nom; selHost.appendChild(o);
  }
  selHost.value=RED.host;
  selHost.addEventListener("change",()=>{RED.host=selHost.value;});
  const lblPings=document.createElement("label"); lblPings.className="red-ctrl-lbl"; lblPings.textContent="Pings:"; lblPings.htmlFor="redPings";
  const inp=document.createElement("input"); inp.id="redPings"; inp.className="red-ctrl-num"; inp.type="number"; inp.min="4"; inp.max="60"; inp.value=RED.pings; inp.title=TR("numero_de_pings");
  inp.addEventListener("change",()=>{RED.pings=inp.value;});
  const b=document.createElement("button"); b.id="btnEstabilidad"; b.className="btn primario"; b.textContent=TR("probar_btn");
  b.addEventListener("click",async()=>{
    b.disabled=true; b.textContent=TR("probando");
    redBloquearUI(true);
    try{
      const host=selHost.value==="gateway"?((RED.info&&RED.info.gateway)||"1.1.1.1"):selHost.value;
      const r=await apiGet("/api/red/estabilidad?host="+encodeURIComponent(host)+"&pings="+encodeURIComponent(inp.value||"15"));
      RED.estabilidad=r.estabilidad;
    }catch(err){ RED.estabilidad={error:String(err&&err.message?err.message:err)}; }
    finally{ redBloquearUI(false); }
    renderTabs();
  });
  fila.appendChild(lblHost); fila.appendChild(selHost); fila.appendChild(lblPings); fila.appendChild(inp); fila.appendChild(b); t.appendChild(fila);
  const e=RED.estabilidad;
  if(e){
    const g=document.createElement("div"); g.className="metricas";
    const filas=[[TR("latencia_media"),e.promedio==null?"—":e.promedio+" ms"],[TR("min_max"),(e.min==null?"—":e.min+" ms")+" / "+(e.max==null?"—":e.max+" ms")],[TR("jitter"),e.jitter==null?"—":e.jitter+" ms"],[TR("perdida_de_paquetes"),e.perdida==null?"—":e.perdida+"%"],["Recibidos / Enviados",(e.recibidos==null?"—":e.recibidos)+" / "+(e.pings==null?"—":e.pings)],[TR("host"),e.host||"—"]];
    for(const [etiqueta,valor] of filas){
      const c=document.createElement("div"); c.className="metrica";
      const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
      const ev=document.createElement("div"); ev.className="etiqueta"; ev.textContent=etiqueta;
      c.appendChild(v); c.appendChild(ev); g.appendChild(c);
    }
    t.appendChild(g);
    if(e.error){
      const nota=document.createElement("div"); nota.className="subtitulo"; nota.textContent=e.error;
      t.appendChild(nota);
    }
  }
  cont.appendChild(t);
}
