//! These cases also serve as positive controls for temporary production mutants.
use openrailsrs_fuzz::{TARGETS, exercise_structured};

macro_rules! oracle {
    ($name:ident,$target:literal) => {
        #[test]
        fn $name() {
            for input in [
                &[0u8; 32][..],
                &[255u8; 32][..],
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9][..],
                &[][..],
            ] {
                exercise_structured($target, input);
            }
        }
    };
}
oracle!(semantic_oracle_stf, "stf");
oracle!(semantic_oracle_simisa, "simisa");
oracle!(semantic_oracle_textures, "textures");
oracle!(semantic_oracle_shapes, "shapes");
oracle!(semantic_oracle_terrain, "terrain");
oracle!(semantic_oracle_sigscript, "sigscript");
oracle!(semantic_oracle_multiplayer, "multiplayer");

#[test]
fn varied_valid_structures_reach_every_oracle() {
    for target in TARGETS {
        for value in 0..64u8 {
            let input = (0..48u8)
                .map(|i| i.wrapping_mul(37).wrapping_add(value))
                .collect::<Vec<_>>();
            exercise_structured(target, &input);
        }
    }
}
