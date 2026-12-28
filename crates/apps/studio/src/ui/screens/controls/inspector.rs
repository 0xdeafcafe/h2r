use super::*;
use crate::ui::kit::field::{Combo, Number, TextField};
use crate::ui::kit::form::{self, Settings};
use crate::ui::kit::rename::Draft;
use content::controls::bake;

pub(super) struct Inspector {
    name: Option<Draft<(usize,String)>>,
    open: [bool;4],
    checked: Option<(usize,u64,Option<String>)>,
}

impl Default for Inspector {
    fn default() -> Self {
        Self { name:None, open:[true;4], checked:None }
    }
}

fn number(ui:&Ui, rows:Settings, id:&str, name:&str, does:&str, value:f32, range:[f32;2], unit:&str, places:usize, usual:f32, off:Option<&str>) -> f32 {
    rows.show(ui,name,|w| {
        let mut v = value;
        let tip = Tip::new(name,does).key(Bound::Focused("Return to type. Right-click to reset."));
        Number::new(id,tip,w).step(0.1,places).ends(range).unit(unit).usual(usual).off(off).show(ui,&mut v);
        if off.is_none() && ui.is_item_clicked_with_button(MouseButton::Right) { usual }
        else { v.clamp(range[0],range[1]) }
    })
}

impl Inspector {
    pub(super) fn cursor(&mut self,cx:&mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let mut set = app.controls.cursor_set().clone();
        let pressed = app.controls.pressed;
        let off = app.controls.stock().then_some(COPY);
        let rows = Settings::new(ui,&["Name","Used by","Size","Across","Down"]);
        rows.show(ui,"Name",|w| {
            let key = (app.controls.cursor,set.name.clone());
            if self.name.as_ref().is_none_or(|d| d.of != key) {
                self.name = Some(Draft::new(key,&set.name).unfocused());
            }
            let draft = self.name.as_mut().unwrap();
            let field = TextField::new("controls-property-name",Tip::new("Name","The name of this cursor set"),"",w).off(off);
            if let Some(done) = draft.field_checked(ui,field,true,content::controls::check_name) {
                if let Some(name) = done { set.name = name; }
                self.name = None;
            }
        });
        let who = list::user(&set);
        if let Some(i) = rows.show(ui,"Used by",|w| {
            Combo::new("controls-user",Tip::new("Used by","Choose the characters that use this cursor in the game"),list::USERS[who],w)
                .off(off).choose(ui,&list::USERS,who)
        }) {
            set.spartan = i & 1 != 0;
            set.elite = i & 2 != 0;
        }
        set.size = number(ui,rows,"controls-size","Size","Width of the picture on the menu",set.size as f32,[1.0,32.0],"px",0,32.0,off).round() as u32;
        form::band(ui,"controls-hot","Hot spot","",&mut self.open[0]);
        if self.open[0] {
            let mut hot = set.hot[usize::from(pressed && !set.same)];
            for (i,id,name,does) in [(0,"controls-across","Across","Distance from the left of the picture"),(1,"controls-down","Down","Distance from its top")] {
                hot[i] = number(ui,rows,id,name,does,hot[i] as f32,[0.0,127.0],"px",0,8.0,off).round() as u32;
            }
            rows.show(ui,"",|_| {
                button::check(ui,"controls-same",&Tip::new("Same for both","Use this click point for Rest and Pressed"),&mut set.same,false,off);
            });
            place(&mut set,pressed,hot);
        }
        if &set != app.controls.cursor_set() {
            app.controls.error = app.controls_drag(set,ui.is_mouse_down(MouseButton::Left)).err();
        }
        let d = &app.controls;
        if self.checked.as_ref().is_none_or(|(i,r,_)| (*i,*r) != (d.cursor,d.revision)) {
            let why = [false,true].into_iter().find_map(|p| bake::check(d.cursor_set(),p).err());
            self.checked = Some((d.cursor,d.revision,why));
        }
        if let Some((_,_,Some(why))) = &self.checked {
            words::paragraph(ui,why,crate::ui::kit::tokens::GOLD,ui.content_region_avail()[0]);
        }
    }
}
