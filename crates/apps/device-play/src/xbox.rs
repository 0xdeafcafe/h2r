//! The Xbox. Its recipe (docs/apps/uwp-host/xbox.md) builds and signs one
//! package and sends all of it: the console lets no other program near an
//! app's files, so nothing is sent apart from the app and nothing follows it.

use crate::board::{Mend, Stage, Trouble};
use crate::build::Places;
use crate::find::address;
use crate::kept::{Put, now};
use crate::run::{Order, Progress, What, With, no_sources};
use crate::tools::{Call, Fail};

const RECIPE: &str = "scripts/device.sh";

fn call(places: &Places, order: &Order, action: &str) -> Call {
    let sends = &order.sends;
    let mut call = Call::new("bash")
        .dir(&places.root)
        .args([RECIPE, "xbox", action]);
    if action != "build" {
        call = call.arg(format!("ip={}", order.device.id));
    }
    if action != "run" {
        for (key, value) in [
            ("iso", &sends.iso),
            ("mappack", &sends.mappack),
            ("halo1", &sends.halo1),
            ("halo3", &sends.halo3),
            ("keys", &sends.xbox_keys),
        ] {
            if !value.trim().is_empty() {
                call = call.arg(format!("{key}={}", value.trim()));
            }
        }
    }
    call
}

/// Does all of `order`. Nothing in the error means that it was stopped.
pub fn go(progress: &Progress, order: &Order, with: &With) -> Result<(), Option<Trouble>> {
    let memory = with.memory;
    let run = |action: &str| -> Result<(), Fail> {
        let call = call(with.places, order, action);
        let ran = with.tools.run(&call, &progress.stop, &mut |line| {
            progress.tell(&line.chars().take(90).collect::<String>(), None);
        });
        ran.map(|_| ())
    };
    progress.stage(order, memory, Stage::Check, || {
        address(&order.device.id).map_err(Fail::Said)?;
        if let Some(trouble) = no_sources(with.places) {
            return Err(trouble.into());
        }
        if !cfg!(target_os = "macos") && !cfg!(test) {
            return Err(Fail::Said("the Xbox's recipe needs a Mac".into()).into());
        }
        if matches!(order.what, What::Front(_)) {
            return Err(Trouble {
                what: "A single level can't be sent to an Xbox".into(),
                todo: "Play the game itself there: the console takes the app as a whole".into(),
                mend: Some(Mend::Again),
                said: String::new(),
            }
            .into());
        }
        Ok(())
    })?;
    progress.stage(order, memory, Stage::Build, || Ok(run("build")?))?;
    // It builds again first, which finds nothing to do, and starts the app.
    progress.stage(order, memory, Stage::Install, || {
        run("install")?;
        let of = Put {
            app: String::new(),
            commit: short(with),
            at: now(),
        };
        let kept = memory.change(&order.device.id, |d| d.put = Some(of));
        kept.map_err(|e| Fail::Said(format!("keeping what was put there: {e}")))?;
        Ok(())
    })?;
    for stage in [Stage::Content, Stage::Start, Stage::Connect] {
        progress.stage(order, memory, stage, || Ok(()))?;
    }
    Ok(())
}

fn short(with: &With) -> String {
    let call =
        Call::new("git")
            .arg("-C")
            .arg(&with.places.root)
            .args(["rev-parse", "--short", "HEAD"]);
    let said = with.tools.run(&call, &Default::default(), &mut |_| {});
    said.map(|s| String::from_utf8_lossy(&s).trim().to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Kind, Sends, Stands};
    use crate::content::Hashes;
    use crate::kept::Memory;
    use crate::run::Front;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    #[test]
    fn todays_recipe_runs_behind_the_same_stages() {
        let temp = Temp::new("xbox");
        let places = crate::build::tests::places(&temp);
        let (memory, hashes) = (Memory::open(&temp.0), Hashes::open(&places.work));
        std::fs::create_dir_all(&places.root).unwrap();
        std::fs::write(places.root.join("Cargo.toml"), b"[workspace]").unwrap();
        let tools = Acted::default().says("rev-parse", "abc1234\n");
        let mut order = Order {
            device: crate::build::tests::device(Kind::Xbox),
            sends: Sends {
                iso: "/discs/halo 2.iso".into(),
                ..Sends::default()
            },
            what: What::Game,
            clean: false,
        };
        order.device.id = "192.0.2.4".into();
        let with = With {
            tools: &tools,
            // Nothing asks it: the recipe has no driver.
            driver: &crate::quest::Quest,
            places: &places,
            hashes: &hashes,
            memory: &memory,
        };
        let progress = Progress::new(&order, &memory);
        assert!(go(&progress, &order, &with).is_ok());
        assert_eq!(
            tools.asked("xbox install ip=192.0.2.4 iso=/discs/halo 2.iso"),
            1
        );
        let done = |s: &crate::board::Step| matches!(s.stands, Stands::Done(_));
        assert!(progress.run().steps.iter().all(done));
        assert_eq!(memory.of("192.0.2.4").put.unwrap().commit, "abc1234");

        order.what = What::Front(Front::default());
        let progress = Progress::new(&order, &memory);
        let trouble = go(&progress, &order, &with).unwrap_err().unwrap();
        assert!(trouble.todo.contains("the game itself"));
    }
}
