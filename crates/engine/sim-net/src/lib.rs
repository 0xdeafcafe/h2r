//! Native network replication (docs/live/netcode-options.md): the slice
//! of the simulation that decides what each machine is sent. Pure: it
//! reads typed inputs a bridge builds from the `World`'s stores and owns no
//! guest memory. Each kernel names the retail function it reproduces; the
//! differentials in `sim_bridge::net_diff` run the lifted body beside it.
//!
//! ```text
//!  World stores --> Target, ViewerPlayer --> relevance --> priority
//!                                                             |
//!  NetTuning::RETAIL ------------------------------------> View::fill --> wire
//!  NetLimits::RETAIL (slot widths, rows)          rate --> budget
//! ```

pub mod entity_deletion_telemetry;
pub mod entity_replication_view;
pub mod friend_presence;
pub mod leaderboard_statistics;
pub mod matchmaking_attributes;
pub mod object_replication;
pub mod online_clan;
pub mod online_error_conditions;
pub mod online_messages;
pub mod online_tasks;
pub mod replication_packet_budget;
pub mod payload;
pub mod socket_options;
pub mod time_synchronize_message;
pub mod transport_address;
pub mod transport_transitions;
pub mod storage_requests;
pub mod simulation_lifecycle;
pub mod session_parameters;
pub mod session_lookup;
pub mod replication_registration;
pub mod player_status_order;
pub mod local_user_identifier;
pub mod engine_baselines;
pub mod endpoint_reset;
pub mod connection_loss;
pub mod channel_state;
pub mod apply;
pub mod budget;
pub mod candidate;
pub mod control;
pub mod correction;
pub mod device;
pub mod event;
pub mod events;
pub mod fill;
pub(crate) mod frame;
pub mod globals;
pub mod limits;
pub mod modes;
pub mod player;
pub mod priority;
pub mod producer;
pub mod aim;
pub mod kinds;
pub mod object;
pub mod quantize;
pub(crate) mod range;
pub(crate) mod quantize_tables;
pub mod rate;
pub mod relevance;
pub mod replicate;
pub mod retail_block;
pub mod settings;
pub mod statborg;
pub mod space;
pub mod stream;
pub mod tags;
pub mod tuning;
pub mod unit;
pub mod vector;
pub mod view;
pub mod wire;

pub use limits::NetLimits;
pub use settings::HostSettings;
pub use tuning::NetTuning;
