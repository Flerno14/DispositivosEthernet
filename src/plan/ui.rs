use super::*;
const HEADER: &str = "\u{feff}MAC;Novo IP;Máscara;Gateway;Apelido;Série\r\n";
impl App {
    pub(crate) fn plan_dialog(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(mut p) = self.plan.take() else {
            return;
        };
        if p.pick {
            p.pick = false;
            match csv_dialog::import(frame)
                .and_then(|path| path.map(|s| sheet::read(&s)).transpose())
            {
                Ok(Some(rows)) => {
                    p = Plan {
                        rows,
                        link: self.connection(),
                        user: "admin".into(),
                        ..Default::default()
                    };
                    p.advance(self, true)
                }
                Err(e) => p.notice = e,
                _ => {}
            }
        }
        if p.running() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            p.stop = true
        }
        let mut close = false;
        egui::Modal::new(egui::Id::new("network_plan")).show(ctx,|ui|{
 let screen=ctx.screen_rect();
 ui.set_width((screen.width()-60.).clamp(300.,1060.));
 egui::ScrollArea::vertical().id_salt("outer").max_height((screen.height()-56.).max(220.)).show(ui,|ui|{
 ui.horizontal_wrapped(|ui|{
 ui.heading("Rede por planilha");
 caption(ui,&format!("SDK Intelbras/Dahua · {}",self.connection().ip));
 if ui.add_enabled(!p.running()&&!p.confirm,egui::Button::new("Fechar")).clicked(){close=true}
 });
 if !p.notice.is_empty(){ui.colored_label(Color32::DARK_RED,&p.notice);}
 if p.rows.is_empty(){
 ui.separator();
 ui.strong("1. Prepare as alterações");
 ui.label("Baixe o modelo preenchido com os MACs e séries da busca. Exclua as linhas que não deseja alterar e informe um novo IP fixo, máscara e gateway. Apelido e série são opcionais.");
 caption(ui,"CSV UTF-8 ou XLSX de uma aba · até 256 linhas · 4 MB · sem fórmulas nem senhas");
 ui.horizontal_wrapped(|ui|{
 if ui.button("Baixar modelo CSV").clicked(){
 let mut s=String::from(HEADER);let mut n=0;
 for d in &self.devices{
 if d.blocked()||d.detail("serial").is_empty()||d.source=="Cache ARP"||favorites::normalized_mac(&d.mac).is_none(){continue}
 let fields=[d.mac.as_str(),"",d.detail("mask"),d.detail("gateway"),"",d.detail("serial")];
 s.push_str(&fields.map(activity::csv_value).join(";"));s.push_str("\r\n");n+=1;if n==256{break}
 }
 self.export_catalog(s,n)
 }
 if primary(ui,"Importar CSV ou XLSX",self.busy.is_empty()){p.pick=true}
 });
 ui.separator();
 ui.strong("2. Confira antes de aplicar");
 ui.label("A importação consulta a rede sem alterar as câmeras. Revise os valores atuais e aprove cada linha. Selecione equipamentos com o mesmo acesso por vez.");
 return
 }
 let count=p.rows.iter().filter(|r|r.approved).count();
 let failed=p.rows.iter().filter(|r|r.state==State::Failed).count();
 let done=p.rows.iter().filter(|r|r.state==State::Done).count();
 let uncertain=p.rows.iter().any(|r|r.state==State::Unknown);
 let running=p.running();
 ui.horizontal_wrapped(|ui|{
 ui.strong(format!("{} linhas",p.rows.len()));
 ui.colored_label(DARK_GREEN,format!("{done} confirmadas"));
 ui.label(format!("{count} aprovadas · {failed} bloqueadas"));
 ui.add(egui::TextEdit::singleline(&mut p.filter).hint_text("MAC, IP ou apelido").desired_width(180.));
 });
 if let Some((i,op))=p.active{
 ui.horizontal_wrapped(|ui|{
 let verb=match op{"ports"=>"Lendo rede","apply"=>"Aplicando",_=>"Confirmando"};
 ui.label(format!("{verb} · linha {} · {}",p.rows[i].line,p.rows[i].mac));
 if ui.add_enabled(!p.stop,egui::Button::new(if p.stop{"Parando…"}else{"Parar após esta câmera"})).clicked(){p.stop=true}
 });
 }
 ui.separator();
 let filter=p.filter.trim().to_lowercase();
 egui::ScrollArea::vertical().id_salt("plan_rows").max_height((screen.height()-398.).clamp(148.,540.)).auto_shrink([false,true]).show(ui,|ui|{
 for r in &mut p.rows{
 if !filter.is_empty()&&![&r.mac,&r.alias,&r.ip,&r.previous,&r.identity].iter().any(|s|s.to_lowercase().contains(&filter))&&!p.confirm{continue}
 if p.confirm&&!r.approved{continue}
 ui.push_id(r.line,|ui|{
 ui.horizontal_wrapped(|ui|{
 ui.strong(format!("#{}  {}",r.line,r.mac));
 if !r.alias.is_empty(){ui.label(&r.alias);}
 caption(ui,if r.identity.is_empty(){&r.serial}else{&r.identity});
 if r.state==State::Ready&&!p.confirm{ui.add_enabled(!running&&!uncertain,egui::Checkbox::new(&mut r.approved,"Aprovar"));}
 if r.state!=State::Ready{ui.colored_label(match r.state{State::Failed|State::Unknown=>Color32::DARK_RED,State::Done=>DARK_GREEN,_=>INK},if r.note.is_empty(){"Na fila"}else{&r.note});}
 });
 ui.horizontal_wrapped(|ui|{
 caption(ui,if r.before.is_empty(){"Sem leitura"}else{&r.before});
 ui.strong(format!("→  {} · {} · {}",r.ip,r.mask,r.gateway));
 });
 ui.separator();
 });
 }
 });
 if running{return}
 if uncertain{ui.colored_label(Color32::DARK_RED,"Lote interrompido. Exporte o relatório e faça outra busca para conferir a rede. Não repita o envio.");}
 else if p.confirm{
 ui.label(format!("Alterar o IP de {count} equipamento(s), um por vez? O vídeo pode cair temporariamente. Confira todas as linhas acima."));
 ui.horizontal_wrapped(|ui|{
 if primary(ui,"Confirmar alterações",count>0){p.confirm=false;p.advance(self,false)}
 if ui.button("Voltar").clicked(){p.confirm=false}
 });
 return
 }else if p.rows.iter().any(|r|r.state==State::Ready){
 login_fields(ui,"Usuário das câmeras aprovadas",&mut p.user,&mut p.password);
 let valid=!p.user.trim().is_empty()&&!p.password.is_empty()&&p.user.len()<=15&&p.password.len()<=15&&!p.user.contains('\0')&&!p.password.contains('\0');
 caption(ui,"SDK · até 15 bytes por campo. Apenas as linhas aprovadas serão alteradas, inclusive as ocultas pelo filtro.");
 if primary(ui,&format!("Revisar {count} alterações"),count>0&&valid){p.confirm=true;p.filter.clear();}
 }
 ui.horizontal_wrapped(|ui|{
 if ui.button("Exportar relatório CSV").clicked(){self.export_catalog(p.csv(),p.rows.len());}
 if failed>0&&!uncertain&&ui.button("Revalidar falhas").clicked(){
 for r in &mut p.rows{r.approved=false;if r.state==State::Failed{r.mark(State::Waiting,"");r.before.clear();r.token.clear();}}
 p.filter.clear();p.advance(self,true)
 }
 });
 caption(ui,"Exporte o relatório antes de fechar. Para corrigir os dados, edite a planilha e importe novamente.");
 });
 });
        if !close {
            self.plan = Some(p)
        }
    }
}
