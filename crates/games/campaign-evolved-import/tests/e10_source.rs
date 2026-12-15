use std::path::PathBuf;

use campaign_evolved_import::source::read_e10_scenario;

#[test]
fn e10_keeps_source_bsp_order_starts_placements_and_volumes() {
    let (Some(paks), Some(definitions)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let scenario = read_e10_scenario(
        &PathBuf::from(paks).join("pakchunk510-Windows.utoc"),
        &PathBuf::from(definitions),
    )
    .unwrap();

    let order = [4, 8, 6, 11, 1, 7, 2, 9, 3, 5, 10];
    assert_eq!(scenario.bsps.len(), order.len());
    for (bsp, index) in scenario.bsps.iter().zip(order) {
        let leaf = bsp.structure.rsplit('\\').next().unwrap();
        assert!(leaf.starts_with(&format!("bsp_{index}_")), "{leaf}");
        assert_eq!(bsp.lighting, bsp.structure);
    }
    assert_eq!(scenario.zones.len(), 5);
    assert_eq!(scenario.starts.len(), 32);
    for start in &scenario.starts {
        assert!(scenario.bsps.iter().any(|bsp| {
            bsp.bounds
                .into_iter()
                .zip(start.position)
                .all(|([min, max], point)| (min - 0.001..=max + 0.001).contains(&point))
        }));
    }
    assert_eq!(scenario.volumes.len(), 162);
    assert_eq!(scenario.object_names.len(), 878);
    assert!(
        scenario
            .placements
            .iter()
            .any(|entry| entry.block == "scenery" && entry.asset.is_some())
    );
}
