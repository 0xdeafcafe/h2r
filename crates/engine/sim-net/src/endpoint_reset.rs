//! The state a network link, a simulation world and a simulation view start in.

/// Traffic counted over one window.
#[derive(Clone, Copy, Debug)]
pub struct TrafficWindow {
    pub count: u32,
    pub bytes: u32,
    pub rate: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct NetworkLinkStart {
    pub open: bool,
    pub socket: u32,
    pub connected: bool,
    pub address: [u32; 4],
    pub handles: [u32; 2],
    pub windows: [TrafficWindow; 4],
}

const IDLE: TrafficWindow = TrafficWindow {
    count: 0,
    bytes: 0,
    rate: 0.0,
};

pub const NETWORK_LINK: NetworkLinkStart = NetworkLinkStart {
    open: false,
    socket: 0,
    connected: false,
    address: [0; 4],
    handles: [0; 2],
    windows: [IDLE; 4],
};

/// A simulation world's player entry.
#[derive(Clone, Copy, Debug)]
pub struct PlayerEntry {
    pub identifiers: [u32; 3],
    pub data: [u32; 3],
    pub update: u32,
    pub flags: [u8; 2],
}

/// A simulation world's actor entry.
#[derive(Clone, Copy, Debug)]
pub struct ActorEntry {
    pub identifiers: [u32; 2],
    pub update: u32,
    pub flag: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct SimulationWorldStart {
    /// Every player entry.
    pub player: PlayerEntry,
    pub players: u32,
    /// Every actor entry.
    pub actor: ActorEntry,
    pub actors: u32,
    pub mode: u32,
}

pub const SIMULATION_WORLD: SimulationWorldStart = SimulationWorldStart {
    player: PlayerEntry {
        identifiers: [u32::MAX; 3],
        data: [0; 3],
        update: 0,
        flags: [0; 2],
    },
    players: 16,
    actor: ActorEntry {
        identifiers: [u32::MAX; 2],
        update: 0,
        flag: 0,
    },
    actors: 16,
    mode: 0,
};

#[derive(Clone, Copy, Debug)]
pub struct SimulationViewStart {
    pub established: bool,
    pub channel: [u32; 3],
    pub statistics: [u32; 8],
    pub synchronized: bool,
    pub links: [u32; 2],
}

pub const SIMULATION_VIEW: SimulationViewStart = SimulationViewStart {
    established: false,
    channel: [0; 3],
    statistics: [0; 8],
    synchronized: false,
    links: [0; 2],
};
