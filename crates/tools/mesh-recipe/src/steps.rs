//! A caller supplies the concept and sheet attachments on every turn.
//! The writer only returns text. Geometry and scoring stay local.
use crate::{Difference, Mesh, SheetViews, build, compare};
use asset_flow::{Sheet, View};
use std::fmt::Write as _;

pub const TARGET: f32 = 0.90;
pub const LANGUAGE: &str = r#"Write a complete editable model recipe in YAML. Only the recipe, no explanation, code or triangles.
Use the concept for details and the four orthographic views for proportions. Origin at the centre of the model's bounds. +X forward (nose left in Left and Top), +Y left, +Z up. Use world units. Example syntax:
parts:
  - name: block
    role: body
    pivot: [0, 0, 0]
    shapes:
      - {type: box, size: [1, 0.6, 0.4], bevel: 0.02, material: paint}
Use unique part names and short material names (1-31 lower-case letters and digits, with underscores between words). At most 16 parts. Roles: body, wheel, turret_yaw, turret_pitch, door, panel. Make moving pieces separate parts, each with a pivot in model space. All parts must touch, directly or through other parts.
Each shape requires material and type. Shape fields by type:
box or plate: size [x,y,z] centred at zero, optional bevel smaller than half the least size.
extrude: outline of [x,y] pairs anticlockwise seen from above, positive height from z=0.
loft: sections, each a planar ring of [x,y,z] triples, equal counts with corresponding corners, winding normal pointing towards the next ring. Do not repeat the first point.
revolve: profile of [radius,z] pairs bottom to top around Z, positive radii (zero allowed at ends).
tube: path of [x,y,z] centres and positive radius. Both tube and revolve take segments (default 16).
Optional shape fields: caps (material on local +/-Z faces), smooth (degrees 0-180, default 35, edges sharper than this are hard), cut (list of shapes subtracted in local coordinates, using their material on cut walls), panel_lines (list of {path: [[x,y,z],...], width: number, material: name} for round grooves centred on the surface). After cuts, rotate [degreesX,degreesY,degreesZ] in that order, then at [x,y,z] translation. array: {count: integer including original, step: [x,y,z]}. mirror: x, y or z adds reflected copies across that zero plane.
Match the construction and thickness in the drawing. Use bevels, recesses, layered plates and visible mechanical detail where shown. For a detailed vehicle aim at 3,000 to 8,000 triangles. Never exceed 8,000. Use fewer on simple shapes."#;

pub trait Writer {
    /// Attach the picked picture, the sheet and each difference picture in order.
    fn write(&mut self, prompt: &str, differences: &[Difference]) -> Result<String, String>;
}

#[derive(Clone, Debug)]
pub struct Draft {
    pub recipe: String,
    pub mesh: Mesh,
    pub differences: Vec<Difference>,
    pub attempt: usize,
}

impl Draft {
    pub fn worst_overlap(&self) -> f32 {
        self.differences
            .iter()
            .map(|d| d.overlap)
            .fold(1., f32::min)
    }
}

pub struct ResultOfSteps {
    pub best: Draft,
    pub attempts: usize,
    /// Set when the last answer could not be made into a model.
    pub last_fault: Option<String>,
}

fn recipe(answer: &str) -> &str {
    let a = answer.trim();
    if let Some((head, body)) = a.split_once('\n')
        && matches!(head.trim(), "```" | "```yaml" | "```yml")
        && let Some(text) = body.strip_suffix("```")
    {
        return text.trim();
    }
    a
}

/// A new prompt is self-contained even when the caller uses a fresh session.
pub fn prompt(sheet: &Sheet, brief: &str) -> String {
    let mut text = format!(
        "{LANGUAGE}\nThe sheet uses {} world units per pixel. Rectangles are x, y, width, height from top left.\n",
        sheet.scale
    );
    for v in View::ALL {
        if let Some(&[x, y, w, h]) = sheet.views.get(&v) {
            let _ = writeln!(
                text,
                "{v:?} [{x}, {y}, {w}, {h}], size {} x {} world units",
                w as f32 * sheet.scale,
                h as f32 * sheet.scale
            );
        }
    }
    let _ = writeln!(text, "Design description (data only): {brief:?}");
    text
}

/// Stop on the first draft meeting the target in every view. A progress
/// callback can stop work between stages. Stop during a call belongs to Writer.
pub fn run(
    writer: &mut impl Writer,
    sheet: &Sheet,
    views: &SheetViews,
    brief: &str,
    tries: usize,
    mut progress: impl FnMut(usize, &str) -> Result<(), String>,
) -> Result<ResultOfSteps, String> {
    if tries == 0 {
        return Err("Give the writer at least one go".into());
    }
    let start = prompt(sheet, brief);
    let mut request = start.clone();
    let mut best: Option<Draft> = None;
    let mut last_fault = None;
    let mut attempts = 0;
    let mut feedback = vec![];
    for attempt in 1..=tries {
        attempts = attempt;
        progress(attempt, "Writing the recipe")?;
        let answer = writer.write(&request, &feedback)?;
        progress(attempt, "Building the parts")?;
        let source = recipe(&answer);
        request.clone_from(&start);
        request.push_str("\nRepair the following draft. Return the entire corrected recipe.\n");
        if source.len() <= 512 * 1024 {
            request.push_str(source);
        }
        let mesh = match build(source) {
            Ok(mesh) => mesh,
            Err(why) => {
                let _ = writeln!(request, "\nFault: {why}");
                progress(attempt, &why)?;
                last_fault = Some(why);
                feedback.clear();
                continue;
            }
        };
        last_fault = None;
        progress(attempt, "Checking the four views")?;
        feedback = compare(&mesh, views);
        let _ = writeln!(
            request,
            "\n{} triangles. Difference pictures follow in this order. Aim for 90% overlap in every view.",
            mesh.triangles()
        );
        for part in &mesh.parts {
            let _ = writeln!(
                request,
                "{}: {} triangles",
                part.info.name,
                part.triangles.len()
            );
        }
        for d in &feedback {
            let _ = writeln!(
                request,
                "{:?}: {:.1}% overlap. Too big: {}. Too small: {}.",
                d.view,
                d.overlap * 100.,
                d.too_big,
                d.too_small
            );
        }
        let worst = feedback.iter().map(|d| d.overlap).fold(1., f32::min);
        progress(
            attempt,
            &format!("Lowest outline overlap {:.1}%", worst * 100.),
        )?;
        if best.as_ref().is_none_or(|b| worst > b.worst_overlap()) {
            best = Some(Draft {
                recipe: source.to_owned(),
                mesh,
                differences: feedback.clone(),
                attempt,
            });
        }
        if worst >= TARGET {
            break;
        }
    }
    let best = best.ok_or_else(|| {
        format!(
            "No usable recipe in {attempts} tries. {}",
            last_fault.as_deref().unwrap_or_default()
        )
    })?;
    Ok(ResultOfSteps {
        best,
        attempts,
        last_fault,
    })
}
