use super::*;
impl App {
    pub(crate) fn monitor_status(&mut self, ui: &mut egui::Ui) {
        let m = &mut self.monitor;
        if !m.active && m.targets.is_empty() {
            return;
        }
        let alerts = m.alerts();
        let status = if !m.active {
            "Encerrado"
        } else if m.paused {
            "Pausado"
        } else {
            "Monitor"
        };
        let label = if alerts > 0 {
            format!("{status} · {alerts} alerta(s)")
        } else {
            format!("{status} · {}", m.targets.len())
        };
        let color = if alerts > 0 {
            Color32::DARK_RED
        } else if m.paused {
            SLATE
        } else {
            DARK_GREEN
        };
        let enabled = self.plan.is_none()
            && !self.updates.open
            && !self.confirm
            && !self.batch.locked()
            && !self.picker.open
            && self.details.is_none()
            && self.preview.is_none()
            && self.health.is_none()
            && self.mosaic.is_none()
            && self.encoder.is_none()
            && !self.firewall.open
            && self.conflict_view.is_none()
            && self.busy.is_empty();
        if ui
            .add_enabled(
                enabled,
                egui::Button::new(RichText::new(label).color(color)),
            )
            .on_hover_text("Ver disponibilidade e alertas na rede local")
            .clicked()
        {
            m.open = true;
        }
    }
    pub(crate) fn monitor_dialog(&mut self, ctx: &egui::Context) {
        if !self.monitor.open {
            return;
        }
        let link = self.connection();
        let busy = self.monitor_busy();
        let mut m = std::mem::take(&mut self.monitor);
        let mut export = false;
        egui::Modal::new(egui::Id::new("availability")).show(ctx,|ui|{
 let screen=ctx.screen_rect();
 ui.set_width((screen.width()-62.).clamp(290.,870.));
 egui::ScrollArea::vertical().id_salt("monitor_outer").max_height((screen.height()-55.).max(240.)).show(ui,|ui|{
 ui.horizontal_wrapped(|ui|{
 ui.heading("Disponibilidade na rede");
 let label=if m.active{"Minimizar"}else{"Fechar"};
 if ui.button(label).clicked()||ctx.input(|i|i.key_pressed(egui::Key::Escape)){m.open=false}
 });
 if m.targets.is_empty(){
 caption(ui,"Confira a presença pelo MAC na rede local. A consulta não testa vídeo ou gravação e não usa senhas.");
 ui.horizontal_wrapped(|ui|{
 ui.selectable_value(&mut m.favorites,false,"Marcados na Central");
 ui.selectable_value(&mut m.favorites,true,"Favoritos da busca");
 });
 let (targets,skipped)=self.candidates(m.favorites);
 let valid=self.scanned&&link.usable()&&self.activity.scan_link==link.label();
 if !valid{ui.colored_label(Color32::DARK_RED,"Faça uma busca com a interface selecionada.");}
 ui.label(format!("{} · {} elegíveis · {skipped} excluídos",link.label(),targets.len()));
 if skipped>0{caption(ui,"Excluídos os IPs fora da sub-rede, em conflito, sem MAC confirmado ou sem descoberta direta.")}
 if targets.is_empty(){ui.label("Marque equipamentos na Central ou selecione favoritos encontrados na busca.");}
 if targets.len()>LIMIT{ui.colored_label(Color32::DARK_RED,"Selecione até 64 equipamentos por sessão.");}
 egui::ScrollArea::vertical().id_salt("review_targets").max_height((screen.height()*0.39).max(110.)).show(ui,|ui|{
 for t in &targets{
 ui.horizontal_wrapped(|ui|{ui.strong(&t.ip);ui.monospace(&t.mac);ui.label(&t.name);});
 }
 });
 interval(ui,&mut m.interval);
 caption(ui,"O monitor continua nas outras telas enquanto o aplicativo está aberto. As mudanças de estado ficam no Histórico.");
 if primary(ui,"Iniciar monitoramento",valid&&!busy&&!targets.is_empty()&&targets.len()<=LIMIT){m.start(link.clone(),targets)}
 return
 }
 let online=m.targets.iter().filter(|t|t.state==State::Online).count();
 let alerts=m.alerts();
 let summary=if !m.active{"Encerrado".into()}else if m.paused{"Pausado".into()}else if busy{"Aguardando operação".into()}else if let Some(next)=m.next{format!("Próxima rodada em {} s",next.saturating_duration_since(Instant::now()).as_secs()+1)}else{format!("Consultando · {} de {}",m.cursor.saturating_sub(m.pending.len()),m.targets.len())};
 ui.horizontal_wrapped(|ui|{
 ui.strong(summary);
 caption(ui,&format!("{} · {} rodadas concluídas",m.link.ip,m.rounds));
 });
 if !m.notice.is_empty(){ui.colored_label(Color32::DARK_RED,&m.notice);}
 ui.horizontal_wrapped(|ui|{
 ui.colored_label(DARK_GREEN,format!("{online} confirmados"));
 ui.colored_label(Color32::DARK_RED,format!("{alerts} alertas"));
 ui.label(format!("{} em verificação",m.targets.len()-online-alerts));
 });
 ui.horizontal_wrapped(|ui|{
 if m.active{
 if m.paused{
 let same=link.usable()&&link.id==m.link.id&&link.ip==m.link.ip&&link.mask==m.link.mask;
 if primary(ui,"Retomar",same&&m.pending.is_empty()){m.paused=false;m.notice.clear();}
 }else{
 if ui.button("Pausar").clicked(){m.pause()}
 if ui.add_enabled(m.next.is_some()&&!busy,egui::Button::new("Verificar agora")).clicked(){m.next=None;}
 }
 if ui.button("Encerrar").clicked(){m.stop()}
 }else if ui.button("Nova seleção").clicked(){m=Monitor{open:true,interval:m.interval,..Default::default()};return}
 if ui.add_enabled(!busy,egui::Button::new("Exportar CSV")).clicked(){export=true;}
 });
 if m.targets.is_empty(){return}
 if m.active{let old=m.interval;interval(ui,&mut m.interval);if old!=m.interval && m.next.is_some(){m.next=Some(Instant::now()+Duration::from_secs(m.interval))}}
 ui.separator();
 ui.horizontal_wrapped(|ui|{
 ui.add(egui::TextEdit::singleline(&mut m.filter).hint_text("IP, MAC, modelo ou apelido").desired_width(235.));
 ui.checkbox(&mut m.alerts_only,"Só alertas");
 });
 let term=m.filter.trim().to_lowercase();
 egui::ScrollArea::vertical().id_salt("presence_list").max_height((screen.height()-380.).max(145.)).show(ui,|ui|{
 let mut count=0;
 for t in &m.targets{
 if m.alerts_only&&!t.state.alert()||![&t.ip,&t.mac,&t.name,&t.observed].iter().any(|v|v.to_lowercase().contains(&term)){continue}
 count+=1;
 ui.separator();
 ui.horizontal_wrapped(|ui|{
 ui.strong(&t.ip);
 let color=if t.state.alert(){Color32::DARK_RED}else if t.state==State::Online{DARK_GREEN}else{SLATE};
 ui.colored_label(color,t.state.label());ui.label(&t.name);ui.monospace(&t.mac);
 if let Some(ms)=t.elapsed{caption(ui,&format!("ARP · {ms} ms"));}
 });
 match t.state{
 State::Different=>{ui.colored_label(Color32::DARK_RED,format!("Respondeu {}. Confira a identidade antes de acessar.",t.observed));}
 State::Changed=>{ui.label("Verificações suspensas. Faça uma nova seleção para este equipamento.");}
 _=>{}
 }
 if !t.last.is_empty(){caption(ui,&format!("Consulta {} · Última presença {} · {} ausências seguidas",t.last,if t.seen.is_empty(){"—"}else{&t.seen},t.misses));}
 }
 if count==0{ui.label("Nenhum equipamento neste filtro.");}
 });
 caption(ui,"Duas ausências seguidas geram alerta. Um MAC diferente gera alerta imediato. Os resultados mostram a última consulta concluída.");
 });
 });
        if export {
            self.export_catalog(m.csv(), m.targets.len());
        }
        self.monitor = m;
    }
}
fn interval(ui: &mut egui::Ui, secs: &mut u64) {
    if *secs == 0 {
        *secs = 30;
    }
    ui.horizontal_wrapped(|ui| {
        caption(ui, "Intervalo após cada rodada");
        for n in [30, 60, 120, 300] {
            ui.selectable_value(secs, n, format!("{n} s"));
        }
    });
}
