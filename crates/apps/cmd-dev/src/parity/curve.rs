//! One controller connection per capture. The runner owns placement.
use super::{Client, Context, Duration, Path, Result, Value, bail, ensure, json};
use h1_objects::parity::curve;
use std::fs;

pub(super) fn run(args: &[String]) -> Result<()> {
    match args {
        [op, expected, probe] if op == "check" => {
            let read = |path: &str| -> Result<Value> {
                Ok(serde_json::from_slice(
                    &fs::read(path).with_context(|| path.to_owned())?,
                )?)
            };
            let result =
                curve::compare(&read(expected)?, &read(probe)?).map_err(anyhow::Error::msg)?;
            println!("{result}");
            ensure!(
                result["pass"] == true,
                "movement differs at tick {}",
                result["first_difference"]
            );
        }
        [op, subject, case, socket, path, vehicle @ ..]
            if op == "capture" && vehicle.len() <= 1 =>
        {
            let mut params = curve::plan(subject, case).map_err(anyhow::Error::msg)?;
            ensure!(
                (case == "flip") == !vehicle.is_empty(),
                "supply the overturned vehicle handle only for flip"
            );
            if let Some(id) = vehicle.first() {
                params["vehicle"] = json!(id);
            }
            let mut client = Client::connect(Path::new(socket))?;
            client.set_timeout(Some(Duration::from_secs(310)))?;
            client.call(agent_proto::method::CLAIM, json!({}))?;
            let mut capture = client.call(agent_proto::probe::method::MOVE, params.clone())?;
            ensure!(
                capture["model"] == "halo1",
                "match does not use Halo 1 physics"
            );
            if subject != "player" {
                let def = capture["initial"]["vehicle"]["definition"]
                    .as_str()
                    .context("missing initial vehicle")?;
                let tags = client.call(
                    agent_proto::hot::method::EDIT_TAGS,
                    json!({"group":"vehi","limit":500}),
                )?;
                let name = tags["tags"]
                    .as_array()
                    .context("missing tags")?
                    .iter()
                    .find(|t| t["tag"] == def)
                    .and_then(|t| t["name"].as_str())
                    .context("unknown vehicle definition")?
                    .to_ascii_lowercase();
                let leaf = name.rsplit(['/', '\\']).next().unwrap();
                let matches = match subject.as_str() {
                    "rocket-warthog" => {
                        matches!(leaf, "rwarthog" | "rocket_warthog" | "rocket warthog")
                    }
                    _ => leaf == subject.as_str(),
                };
                ensure!(matches, "expected {subject}, got {name}");
                capture["tag"] = json!(name);
            } else {
                ensure!(capture["initial"]["vehicle"].is_null(), "player is seated");
            }
            capture["subject"] = json!(subject);
            capture["case"] = json!(case);
            capture["params"] = params;
            fs::write(path, serde_json::to_vec(&capture)?)?;
        }
        _ => bail!(
            "use h2 parity curve capture SUBJECT CASE SOCKET PATH [VEHICLE] or h2 parity curve check EXPECTED PROBE"
        ),
    }
    Ok(())
}
