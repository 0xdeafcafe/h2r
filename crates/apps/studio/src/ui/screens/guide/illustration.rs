//! The project's spring and announcer clips, reduced to their signed peaks.
//! Only the outline is needed in the Guide. No decoder or audio device runs
//! when a page opens, including in the browser.

use super::first::Pictures;
use crate::app::guide::{Line, Section, Topic};
use crate::ui::kit::prose;
use crate::theme;
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len, Pad};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::line;
use crate::ui::kit::waveform::Band;
use crate::ui::screens::home::Pen;
use crate::ui::shell::Cx;

pub(super) fn topic(cx: &mut Cx<'_, '_>, column: &mut Column<'_>, topic: &Topic) {
    let ui = cx.ui;
    if topic.id == "sound" && cx.app.guide_page() == crate::app::guide::START {
        column.band(size::SCREEN_STRIP[0], |area| Band::Preview.show(ui, &SPRING, area.size()));
    } else if matches!(topic.id, "sound" | "voice") {
        let voice = topic.id == "voice";
        waves(ui, column, voice, size::LEVEL_PICTURE);
    } else if let Some(shown) = Pictures::read(cx.app).of(cx, topic.picture()) {
        let height = (column.width() * 0.5).round().min(size::DIALOG_PREVIEW);
        column.band(height, |area| prose::plate(ui, Some(shown), crate::ui::guide::icon(topic.page), area.size()));
    } else {
        if cx.app.guide_page() == crate::app::guide::START {
            column.put(|w| prose::thing(ui, crate::ui::guide::icon(topic.page), topic.name, "", w));
        }
        return;
    }
    column.space(space::WORD);
}

fn waves(ui: &dear_imgui_rs::Ui, column: &mut Column<'_>, voice: bool, height: f32) {
    let (name, peaks) = if voice { ("Attack", &VOICE) } else { ("Spring", &SPRING) };
    column.put(|w| prose::thing(ui, super::Icon::Sound, name, "Example", w));
    column.band(height, |area| Band::Preview.show(ui, peaks, area.size()));
}

/// Keep the editor's names with the numbered parts, even after a rewrite
/// of the guide text. Collapse the columns as the document narrows.
pub(super) fn parts(cx: &mut Cx<'_, '_>, pen: &mut Pen, section: &Section) -> bool {
    if !section.lines.iter().all(|l| matches!(l, Line::Named { .. })) {
        return false;
    }
    let ui = cx.ui;
    let across = prose::names_across(pen.w);
    for (row, group) in section.lines.chunks(across).enumerate() {
        let cells = pen.put(ui, |width| Area::here(ui, [width, size::ROW]).columns(&vec![Len::REST; across], space::EDGE));
        let mut bottom = pen.y;
        for (i, (line, cell)) in group.iter().zip(cells).enumerate() {
            if let Line::Named { name, about } = line {
                let [x, y] = cell.corners().0;
                let mut column = Pen { x, y, w: cell.width() };
                column.put(ui, |w| prose::step(ui, row * across + i, name, about, w));
                bottom = bottom.max(column.y);
            }
        }
        pen.y = bottom + space::EDGE;
    }
    true
}

// Minimum and maximum in each of 192 equal intervals of the mono, 16-bit
// PCM after the WAV header. The last interval includes the tail.
// content/pogo/sounds/spring.wav
const SPRING: [[i16; 2]; 192] = [
    [-4246, 12243], [-16077, 14523], [-15704, 19266], [-4583, 14858], [-22222, 4430], [-22937, 13733], [-9472, 20375], [-21140, 12473],
    [-12168, 9243], [-5672, 18168], [-7858, 14411], [-19520, 6867], [-8924, 6042], [-3555, 14721], [-8422, 11581], [-12683, 9633],
    [-16262, 1369], [-12442, 4606], [-2612, 12348], [-5907, 10232], [-9049, 8645], [-13068, 4377], [-12843, 137], [-9918, 7770],
    [-2048, 11189], [-3846, 7990], [-6300, 5605], [-9305, 5767], [-10288, 1227], [-11206, 3567], [-5077, 8882], [-2611, 7341],
    [-4933, 5566], [-6438, 5085], [-9137, 3756], [-5695, 2015], [-7484, 4834], [-3294, 6973], [-3813, 5066], [-5046, 5297],
    [-4630, 4017], [-7465, 1317], [-5553, 3011], [-3270, 4596], [-1925, 5355], [-3183, 4589], [-4437, 2895], [-5768, 2705],
    [-5946, 1812], [-4605, 4008], [-2716, 3057], [-2251, 4394], [-2948, 3670], [-3897, 1457], [-4940, 2196], [-4833, 2114],
    [-2460, 3414], [-1981, 3834], [-2777, 2990], [-3182, 2067], [-3911, 2332], [-4372, 1542], [-3185, 2031], [-1901, 3285],
    [-2206, 2942], [-2696, 1333], [-1758, 2307], [-3407, 1475], [-3023, 695], [-1469, 2608], [-1896, 2480], [-1968, 2363],
    [-2365, 2157], [-3020, 731], [-1289, 1384], [-2457, 1940], [-1813, 2029], [-1689, 2116], [-2187, 1002], [-420, 1872],
    [-2587, 1261], [-1926, 1147], [-2154, 1947], [-1709, 971], [-513, 1803], [-1905, 1011], [-1237, 1525], [-2260, 1196],
    [-1699, 919], [-1463, 1689], [-1530, 877], [26, 1459], [-1617, 1179], [-1461, 1182], [-1777, 1091], [-1279, 716],
    [-1223, 1393], [-1388, 523], [22, 1253], [-1560, 860], [-917, 985], [-1477, 1099], [-1115, 976], [-1134, 1133],
    [-1219, 501], [-294, 1016], [-1361, 607], [-691, 855], [-1227, 1055], [-1086, 804], [-1043, 975], [-1074, 411],
    [-250, 830], [-1143, 574], [-340, 757], [-978, 914], [-913, 803], [-968, 827], [-977, 344], [-584, 698],
    [-979, 380], [-216, 695], [-800, 743], [-781, 716], [-830, 690], [-886, 355], [-485, 609], [-828, 307],
    [-122, 660], [-723, 626], [-657, 611], [-713, 572], [-767, 332], [-586, 530], [-692, 202], [-24, 597],
    [-655, 552], [-530, 542], [-653, 494], [-647, 261], [-553, 461], [-571, 142], [-15, 502], [-577, 461],
    [-399, 474], [-582, 427], [-561, 293], [-512, 423], [-490, 166], [-3, 416], [-493, 366], [-342, 398],
    [-507, 371], [-478, 263], [-445, 390], [-447, 153], [-26, 366], [-431, 312], [-237, 335], [-433, 322],
    [-403, 272], [-403, 337], [-394, 139], [-126, 320], [-386, 226], [-167, 293], [-375, 284], [-340, 257],
    [-342, 283], [-339, 130], [-139, 272], [-338, 168], [-121, 256], [-326, 257], [-295, 237], [-301, 244],
    [-293, 122], [-182, 232], [-293, 110], [-62, 222], [-278, 226], [-245, 221], [-268, 215], [-259, 114],
    [-177, 201], [-252, 75], [-33, 192], [-237, 170], [-128, 169], [-147, 92], [-57, 49], [-40, 20],
];
// content/announcer/attack.wav
const VOICE: [[i16; 2]; 192] = [
    [0, 0], [-34, 11], [-3108, 8610], [-30933, 21199], [-15807, 14060], [-27361, 14124], [-22215, 15391], [-11287, 9810],
    [-24862, 12829], [-17736, 9859], [-21090, 14993], [-27923, 10470], [-18557, 14000], [-28384, 13417], [-17516, 14949], [-24279, 10204],
    [-17678, 18701], [-23444, 11238], [-15433, 12997], [-17362, 10396], [-14951, 16291], [-19233, 16548], [-21089, 17337], [-11435, 13938],
    [-24717, 18249], [-11610, 14181], [-20004, 16483], [-17341, 14465], [-8011, 8977], [-10314, 5397], [-4725, 3034], [-3282, 2493],
    [-1326, 2206], [-2956, 1826], [-3323, 2326], [-1037, 828], [-1000, -30], [-702, 1344], [-589, 638], [-417, 374],
    [25, 550], [-229, 73], [-195, 94], [-60, 92], [-110, 34], [-112, 34], [-103, 39], [-170, -53],
    [-259, -44], [-193, 167], [-69, 89], [-147, -14], [-83, 32], [-44, 34], [-21, 112], [37, 115],
    [-128, 55], [-94, 50], [-167, 0], [-110, 57], [-133, 28], [-41, 57], [-48, 101], [-211, -9],
    [-55, 112], [-3383, 3534], [-5096, 8497], [-11490, 12399], [-14559, 19245], [-17639, 17905], [-25965, 23690], [-18878, 20045],
    [-23497, 21323], [-16869, 25612], [-16043, 21123], [-14316, 20433], [-12422, 9424], [-7548, 11704], [-9555, 7046], [-12181, 6142],
    [-15958, 8947], [-10821, 9805], [-9509, 13449], [-12566, 11422], [-13777, 11516], [-18713, 8812], [-8231, 10231], [-14793, 11279],
    [-19825, 24933], [-20949, 7273], [-16419, 27212], [-15291, 27249], [-19350, 13844], [-18642, 22215], [-13339, 23440], [-19646, 22343],
    [-16935, 23075], [-15316, 22401], [-15020, 21931], [-14981, 18068], [-18116, 18873], [-18548, 28433], [-13848, 23346], [-14045, 23543],
    [-15747, 17139], [-10199, 22979], [-12644, 25983], [-12729, 12408], [-15169, 21605], [-14447, 26671], [-21343, 14853], [-12990, 19332],
    [-11768, 8477], [-21369, 30933], [-16877, 13972], [-6834, 7935], [-10415, 8883], [-18778, 23289], [-10607, 9341], [-5996, 21105],
    [-15414, 19347], [-9128, 5734], [-15493, 20681], [-10532, 11458], [-4748, 4883], [-17630, 23708], [-11279, 9720], [-5511, 8665],
    [-21901, 25357], [-13518, 12901], [-5578, 9218], [-6929, 8147], [-14575, 21041], [-5864, 4943], [-6901, 12756], [-6190, 4227],
    [-6202, 9885], [-9607, 8743], [-5858, 5057], [-2431, 2454], [-1881, 2867], [-4534, 6195], [-2966, 2938], [-8087, 9867],
    [-3268, 3901], [-1647, 2245], [-2878, 1823], [-7108, 8149], [-5229, 2972], [-1816, 1550], [-1071, 2424], [-1585, 1869],
    [-1023, 1828], [-1647, 1021], [-1076, 993], [-548, 622], [-456, 326], [-73, 470], [-161, 158], [-71, 122],
    [-128, 28], [-11, 115], [2, 78], [-46, 32], [-108, -2], [-188, -99], [-236, -135], [-218, -67],
    [-195, -53], [-239, -144], [-300, -174], [-314, -193], [-314, -179], [-284, -156], [-213, -99], [-385, -83],
    [-3023, 4789], [-1048, 931], [-1805, 2470], [-2697, 2257], [-3376, 4176], [-8851, 8339], [-3314, 3715], [-3532, 3546],
    [-3337, 1608], [-2163, 2711], [-1766, 2241], [-2218, 2144], [-2151, 704], [-1686, 2174], [-1651, 1608], [-1190, 1250],
];

/// Where each numbered part sits in the Sound editor. These are labels,
/// never a second set of controls that appear to play or edit the examples.
pub(super) fn sound(ui: &dear_imgui_rs::Ui, column: &mut Column<'_>, section: &Section) -> bool {
    if column.width() < size::DIALOG_CREATION || section.lines.len() != 8 {
        return false;
    }
    let names: Vec<_> = section.lines.iter().filter_map(|line| match line {
        Line::Named { name, .. } => Some(*name),
        _ => None,
    }).collect();
    if names.len() != 8 || names[0] != "The bar" || names[7] != "Status bar" {
        return false;
    }
    let label = |column: &mut Column<'_>, n: usize| {
        column.put(|w| prose::step(ui, n, "", &format!("*{}*", names[n]), w));
        column.space(space::WORD);
    };
    column.band(size::FORM_W, |diagram| {
        let (a, b) = diagram.paint(t::WINDOW).corners();
        line(&theme::paint(), a, b, t::LINE);
        let mut dock = Dock::new(ui, diagram.pad(Pad::all(space::EDGE)));
        dock.gap(space::EDGE);
        let foot = dock.cut(Edge::Bottom, Len::Is(size::STATUS));
        let side = dock.cut(Edge::Right, Len::Is(size::LEFT.0));
        dock.fill(|area| {
            layout::column_wide(ui, area.width(), |tracks| {
                tracks.put(|width| layout::across(ui, [width, size::PANE_TOOLS], &[Len::REST; 2], space::EDGE, |n, cell| {
                    layout::column_wide(ui, cell.width(), |part| label(part, n));
                }));
                label(tracks, 2);
                waves(ui, tracks, false, size::VALUE_ROW_NUMBER);
                tracks.space(space::WORD);
                label(tracks, 3);
                waves(ui, tracks, true, size::VALUE_ROW_NUMBER);
            });
        });
        side.draw(ui, |area| layout::column_wide(ui, area.width(), |properties| {
            for n in 4..7 {
                label(properties, n);
                if let Line::Named { about, .. } = section.lines[n] {
                    properties.put(|w| prose::say(ui, t::LABEL, about, w));
                }
                properties.space(space::EDGE);
            }
        }));
        foot.draw(ui, |area| prose::step(ui, 7, "", &format!("*{}*", names[7]), area.width()));
    });
    column.space(space::EDGE);
    true
}
