# Offsets in thousandths of a world unit, in each parent bone's space.
# Only the authored adjustments live here. Studio supplies the rest pose.
def offsets: {
  f_l_brow_inner: [1.75, 0, -0.7],
  f_l_brow_outer: [3.8, 0, 0],
  f_l_cheek: [0.55, 0.2, 0],
  f_l_eyelid_lower: [0.3, 0.1, 0],
  f_l_eyelid_upper: [0.25, 0.1, 0],
  f_l_lip_upper: [0.12, 0.4, 0],
  f_l_mouth: [-3.1, -0.25, 0.5],
  f_r_brow_inner: [-1.6, 0.1, 0.75],
  f_r_brow_outer: [-0.6, 0, 0],
  f_r_cheek: [1.85, 0.5, 0],
  f_r_eyelid_lower: [0.88, 0.18, 0],
  f_r_eyelid_upper: [-0.37, 0.15, 0],
  f_r_lip_upper: [2.55, 0.5, 0],
  f_r_mouth: [0.32, 0.15, -0.65],
  hair_l_bangs1: [-0.8, 0, 0.7],
  hair_l_mid1: [0, 0, 1],
  hair_r_bangs1: [0.6, -0.6, -0.55],
  hair_r_mid1: [-0.8, -1.5, -1],
  jaw: [-0.64, 0, 0],
  hair_l_bangs2: [2.4, 0.15, 1.9],
  hair_l_mid2: [-10, -0.5, -1],
  hair_r_mid2: [-13, -3, -5],
  f_l_lip_lower: [0, -0.45, 0],
  f_r_lip_lower: [0, -0.55, 0]
};

def mul($q; $r):
  $q as [$a,$b,$c,$d] | $r as [$x,$y,$z,$w] |
  [$d*$x+$a*$w+$b*$z-$c*$y, $d*$y+$b*$w+$c*$x-$a*$z,
   $d*$z+$c*$w+$a*$y-$b*$x, $d*$w-$a*$x-$b*$y-$c*$z];

def turn($degrees):
  reduce [2,1,0][] as $i (.;
    ($degrees[$i] * 3.141592653589793 / 360) as $a |
    mul(([0,0,0,($a|cos)] | .[$i]=($a|sin)); .));

.nodes[] | .name as $name |
{doc:$doc, node:$name, frame:0} +
(if $name == "head" then {channel:"rotation",value:(.rotation|turn([-14,6,-9]))}
 elif $name == "eye_left" or $name == "eye_right" then
   {channel:"rotation",value:(.rotation|turn([-8,0,-7]))}
 elif offsets[$name] then
   .translation as $t |
   {channel:"translation",value:[range(3) as $i | $t[$i]+offsets[$name][$i]/1000]}
 else empty end)
