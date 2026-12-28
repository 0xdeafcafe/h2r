use std::io::Cursor;

use asset_flow::marks::{Side, Sits};
use asset_flow::{Drive, Mark, Seat, Start};
use map::Map;

use super::*;

tag_defs_data::install_for_tests!();

use crate::fixture::vehicle as fixture;

fn read(tags: &TagSet, asset: &Asset) -> Donor {
    Donor::read(asset, tags, |id| {
        built(tags, id).cloned().map_err(|e| e.to_string())
    })
    .unwrap()
}

#[test]
fn copying_a_donor_fits_contacts_to_authored_axles_and_keeps_real_seat_markers() {
    let (tags, _, mut asset, _) = fixture(Drive::Wheels);
    for (n, wheel) in asset.model.parts.iter_mut().filter(|p| p.role == asset_flow::Role::Wheel).enumerate() {
        wheel.name = format!("new_axle_{n}");
        wheel.pivot[1] *= 1.5;
    }
    let shapes: Vec<_> = asset.model.parts.iter().map(|p| asset_flow::Shaped {
        name: p.name.clone(),
        low: [p.pivot[0] - 0.25, p.pivot[1] - 0.10, 0.0],
        high: [p.pivot[0] + 0.25, p.pivot[1] + 0.10, 0.5],
    }).collect();
    let copied = copy_vehicle_marks(&tags, |id| built(&tags, id).cloned().map_err(|why| why.to_string()), r"fixtures\donor", &asset, &shapes).unwrap();
    assert_eq!(copied.copied_from.as_deref(), Some(r"vehi:fixtures\donor"));
    assert_eq!(copied.drive, Drive::Wheels);
    assert_eq!(copied.wheels().count(), 4);
    for (mark, wheel) in copied.wheels() {
        let part = asset.part(mark.on.as_deref().unwrap()).unwrap();
        assert_eq!(mark.at, part.pivot);
        assert!(wheel.driven);
        assert!((wheel.width - 0.2).abs() < 1e-6);
        assert_eq!(wheel.radius, 0.25);
        assert_eq!(wheel.spring, 0.12);
    }
    let (mark, driver) = copied.seats().find(|(_, seat)| seat.role == Sits::Driver).unwrap();
    assert_eq!(mark.at, [0.0, 0.0, 0.65]);
    assert_eq!(driver.moves_like.as_deref(), Some("fixture_d"));
    assert_eq!(driver.enter, None);
}

#[test]
fn wheeled_tags_reopen_with_the_authored_seats_and_ground_contact() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Wheels);
    asset.physics.weight = Some(60.0);
    asset.physics.speed = Some(12.0);
    asset.physics.marks.push(Mark {
        name: "balance".into(),
        at: [0.2, 0.0, 0.3],
        facing: 0.0,
        on: None,
        what: What::Balance,
    });
    // Another passenger borrows the same rider mode but gets a separate entry.
    let mut passenger = asset.physics.marks.last_chunk::<2>().unwrap()[0].clone();
    passenger.name = "rider_extra".into();
    asset.physics.marks.push(passenger);
    let donor = read(&tags, &asset);
    let path = asset.tag_path();
    let (added, report) = install(&mut tags, &shading, &path, &model, &asset, &donor).unwrap();
    assert_eq!(report.checks.seats_with_entry_and_animation, 3);
    assert_eq!(report.checks.wheel_clearance_metres.len(), 4);
    assert_eq!(report.checks.centre_of_mass, [0.2, 0.0, 0.3]);
    assert!(
        report
            .borrowed
            .iter()
            .any(|b| b.slot == "vehicle animation graph")
    );
    let (bytes, _) = tags.build().unwrap();
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    for (group, path, id) in added.tags {
        assert!(
            map.tags()
                .iter()
                .any(|t| t.id == id && t.group == group && t.name.as_deref() == Some(&path))
        );
    }
}

#[test]
fn rejects_a_floating_wheel_and_rolls_back_tags_and_raw() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Wheels);
    asset.model.parts[1].pivot[2] += 0.05;
    asset.physics.marks[0].at[2] += 0.05;
    let donor = read(&tags, &asset);
    let before = (tags.slots.len(), tags.raw.len());
    let refused = install(
        &mut tags,
        &shading,
        &asset.tag_path(),
        &model,
        &asset,
        &donor,
    )
    .unwrap_err();
    assert_eq!(refused.field, "wheel_0");
    assert_eq!((tags.slots.len(), tags.raw.len()), before);
}

#[test]
fn rejects_balance_outside_ground_contacts_and_missing_seat_entry() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Tracks);
    asset.physics.marks.push(Mark {
        name: "balance".into(),
        at: [3.0, 0.0, 0.6],
        facing: 0.0,
        on: None,
        what: What::Balance,
    });
    let donor = read(&tags, &asset);
    assert_eq!(
        install(
            &mut tags,
            &shading,
            &asset.tag_path(),
            &model,
            &asset,
            &donor
        )
        .unwrap_err()
        .field,
        "balance"
    );
    for mark in &mut asset.physics.marks {
        if let What::Seat(seat) = &mut mark.what {
            seat.enter = None;
        }
    }
    assert_eq!(
        install(
            &mut tags,
            &shading,
            &asset.tag_path(),
            &model,
            &asset,
            &donor
        )
        .unwrap_err()
        .field,
        "rider_0"
    );
}

#[test]
fn hover_writes_lift_rays_and_flight_inherits_whole_body_thrust() {
    for drive in [Drive::Hover, Drive::Fly] {
        let (mut tags, shading, asset, model) = fixture(drive);
        let donor = read(&tags, &asset);
        let path = asset.tag_path();
        install(&mut tags, &shading, &path, &model, &asset, &donor).unwrap();
        let data = built(&tags, tags.find(FourCC(*b"vehi"), &path).unwrap()).unwrap();
        assert_eq!(
            rows(data, 0x2e8, 0x4c).unwrap().len(),
            if drive == Drive::Hover { 3 } else { 0 }
        );
        assert_eq!(
            rows(data, 0x2f8, 0x2a0).unwrap().len(),
            usize::from(drive == Drive::Hover)
        );
    }
}

#[test]
fn a_lost_part_gets_a_damage_state_and_empty_render_and_shot_permutations() {
    let (mut tags, shading, mut asset, model) = fixture(Drive::Wheels);
    asset.damage.health = Some(150.0);
    asset
        .damage
        .loses
        .insert(asset_flow::Hurt::Major, BTreeSet::from(["wheel_1".into()]));
    let donor = read(&tags, &asset);
    let path = asset.tag_path();
    let (added, _) = install(&mut tags, &shading, &path, &model, &asset, &donor).unwrap();
    let hlmt = built(&tags, added.model).unwrap();
    let damage = rows(hlmt, 0x60, 0xf8).unwrap().remove(0);
    assert_eq!(float(&damage, 0x28), 150.0);
    let section = rows(&damage, 0xbc, 0x38).unwrap().remove(0);
    let response = rows(&section, 0xc, 0x50).unwrap().remove(0);
    assert_eq!(sid(&response, 0x1c, &[]), "wheel_1");
    assert_eq!(u16_at(&response, 0x20), 3);
    let region = rows(hlmt, 0x70, 0x10)
        .unwrap()
        .into_iter()
        .find(|r| sid(r, 0, &[]) == "wheel_1")
        .unwrap();
    let permutation = rows(&region, 8, 8).unwrap().pop().unwrap();
    assert_eq!(sid(&permutation, 0, &[]), "lost");
    let shots = built(&tags, tags.find(FourCC(*b"coll"), &path).unwrap()).unwrap();
    let hit_regions = rows(shots, 0x1c, 0xc).unwrap();
    let hidden = &rows(&hit_regions[region.bytes[4] as usize], 4, 0x14).unwrap()
        [permutation.bytes[5] as usize];
    assert!(rows(hidden, 4, 0x44).unwrap().is_empty());
    let vehi = built(&tags, tags.find(FourCC(*b"vehi"), &path).unwrap()).unwrap();
    let friction = rows(vehi, 0x2f0, 0x4c).unwrap();
    let contact = &friction[1];
    assert_eq!(sid(contact, 0x44, &[]), "wheel_1");
    assert_eq!(u16_at(contact, 0x42), 3);
    assert_ne!(u32_at(contact, 4) & (1 << 5), 0);
}

#[test]
fn reads_retail_drive_sources_when_the_disc_is_present() -> Result<(), Box<dyn std::error::Error>> {
    use std::fs::File;
    use std::io::BufReader;
    use tags::schema::{Relocator, Schema};
    let disc = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("../../../../disc/halo2.iso"));
    if !disc.is_file() {
        eprintln!("Skipping vehicle donor test because H2_DISC is absent");
        return Ok(());
    }
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc)?))?;
    let level = iso
        .entries()?
        .into_iter()
        .find(|e| !e.is_dir && e.path.rsplit(['/', '\\']).next() == Some("coagulation.map"))
        .ok_or("the disc has no coagulation.map")?;
    let start = iso.partition_offset() + u64::from(level.sector) * xiso::SECTOR;
    let mut map = Map::from_region(
        BufReader::new(File::open(disc)?),
        start,
        u64::from(level.size),
    )?;
    let reader = Relocator::new(Schema::builtin(), &mut map)?;
    let tags = TagSet::from_map_streamed(&mut map)?;
    for (name, drive) in [
        ("warthog", Drive::Wheels),
        ("scorpion", Drive::Tracks),
        ("ghost", Drive::Hover),
        ("banshee", Drive::Fly),
    ] {
        let path = format!(r"objects\vehicles\{name}\{name}");
        let mut asset = Asset::new(
            "fixture",
            Kind::Vehicle,
            Start::From(format!("vehi:{path}")),
        )?;
        asset.physics.drive = drive;
        asset.physics.marks.push(Mark {
            name: "fixture_driver".into(),
            at: [0.0; 3],
            facing: 0.0,
            on: None,
            what: What::Seat(Seat {
                role: Sits::Driver,
                enter: None,
                from: None,
                reach: 1.0,
                moves_like: None,
            }),
        });
        let donor = Donor::read(&asset, &tags, |id| {
            reader.to_built(id).map_err(|e| e.to_string())
        })?;
        assert_eq!(u16_at(&donor.vehicle, 0x1f0), donor::drive_type(drive));
        assert!(donor.mass > 0.0);
        let row = rows(&donor.vehicle, 0x1c8, 0xb0)?
            .into_iter()
            .find(|row| u32_at(row, 0) & 4 != 0)
            .ok_or("the donor has no driver")?;
        let label = sid(&row, 4, &donor.strings);
        assert!(
            donor.rider_modes.contains_key(&label),
            "{name}: no rider mode {label}"
        );
    }
    Ok(())
}
