// Editorial source pools. Keep visually distinctive material sets separate
// even when they belong to the same game.
export const families = {
  classic: [
    'Classic metal',
    ['a30', 'dangercanyon', 'b40', 'b30', 'deathisland', 'infinity', 'gephyrophobia'],
  ],
  masonry: ['Stone masonry', ['deltatap', '05a_deltaapproach']],
  industrial: ['Industrial panels', ['colossus', 'coagulation']],
  frost: ['Frozen composite', ['lockout']],
  relic: ['Weathered plates', ['dune']],
  silver: ['Silver alloy', ['riverworld', 'construct']],
  lab: ['Containment lab', ['chillout']],
  canopy: ['Forest structures', ['guardian']],
  desert: ['Desert ruins', ['shrine']],
}
export function familyOf(pool) {
  return (
    Object.keys(families).find((key) => pool.every((id) => families[key][1].includes(id))) ?? 'mixed'
  )
}
