# map-pack

The library reads the [Multiplayer Map Pack](../../../docs/formats/content/map-pack.md)
and writes one offer per map. Both the desktop importer and the
`device-mappack` helper use this conversion. Only the desktop importer
handles title updates, the tag store and upgrades of existing installations.

The device builder passes a fresh staging directory. The packaging script
publishes the offers after all selected disc imports succeed.
