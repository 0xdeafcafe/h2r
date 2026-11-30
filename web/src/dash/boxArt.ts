// Where Halo 2's box art is on the room's cover (room/cover.webp), for the
// pictures that show the box art alone: the Games screen's pod
// (gamesModel.ts) and the CD player's orb on the room's TV
// (halo2/dashboard.ts). A pure module, so the room takes it without the
// Games screen's model.

/** The box art's square in a Halo 2 pod: the cover's top middle, under the
 * Xbox banner (fractions of room/cover.webp, 540 x 760): left, top, width, height. */
export const BOX_ART_CROP = [0.15, 0.11, 0.6, 0.426] as const;
