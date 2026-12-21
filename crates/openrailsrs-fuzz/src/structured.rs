//! Bounded valid generators alongside the arbitrary-byte targets. Expected
//! values come from authored inputs, simple models, and captured OR 1.6.1 data.
use openrailsrs_formats as formats;
use std::io::Write;
use std::sync::OnceLock;

struct Input<'a>(&'a [u8]);
impl Input<'_> {
    fn byte(&self, index: usize) -> u8 {
        if self.0.is_empty() {
            0
        } else {
            self.0[index % self.0.len()]
        }
    }
    fn word(&self, index: usize) -> u16 {
        u16::from_le_bytes([self.byte(index), self.byte(index + 1)])
    }
    fn coordinate(&self, index: usize) -> f32 {
        i16::from_le_bytes([self.byte(index), self.byte(index + 1)]) as f32 / 16.
    }
}

pub fn exercise_structured(target: &str, bytes: &[u8]) {
    let input = Input(bytes);
    match target {
        "stf" => stf(&input),
        "simisa" => simisa(&input),
        "textures" => textures(&input),
        "shapes" => shapes(&input),
        "terrain" => terrain(&input),
        "sigscript" => sigscript(&input),
        "multiplayer" => multiplayer(&input),
        _ => panic!("unknown structured target"),
    }
}

fn stf(input: &Input<'_>) {
    let tonnes = 1 + input.word(0) as u32;
    let length = 1 + input.byte(2) as u32;
    let brake = 1 + input.word(3) as u32;
    let mass = if input.byte(5) & 1 == 0 {
        format!("{tonnes}t")
    } else {
        format!("{}kg", tonnes * 1000)
    };
    let source = format!(
        "Wagon ( Harness Name ( \"Fuzz áéíóú\" ) Mass ( {mass} ) Size ( 3m 4m {length}m ) MaxBrakeForce ( {brake}kN ) )"
    );
    let ast = formats::parse_vehicle_text(&source).expect("fuzz oracle: valid wagon syntax");
    let wagon = formats::WagonFile::from_ast(&ast).expect("fuzz oracle: valid wagon fields");
    assert_eq!(
        wagon.mass_kg,
        tonnes as f64 * 1000.,
        "fuzz oracle: wagon mass"
    );
    assert_eq!(wagon.length_m, length as f64, "fuzz oracle: wagon length");
    assert_eq!(
        wagon.max_brake_force_n,
        brake as f64 * 1000.,
        "fuzz oracle: brake force"
    );
    assert_eq!(wagon.name, "Fuzz áéíóú", "fuzz oracle: Unicode name");
    let again = formats::parse(&ast.to_string()).expect("fuzz oracle: AST serialization");
    assert_eq!(
        formats::WagonFile::from_ast(&again).unwrap(),
        wagon,
        "fuzz oracle: typed wagon roundtrip"
    );
}

fn simisa(input: &Input<'_>) {
    let body = format!("JINX0s1t______\r\nWagon ( Mass ( {}t ) )", input.word(0));
    let mut plain = b"SIMISA@@@@@@@@@@".to_vec();
    plain.extend(body.as_bytes());
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(body.as_bytes()).unwrap();
    let mut compressed = b"SIMISA@F@@@@@@@@".to_vec();
    compressed.extend(encoder.finish().unwrap());
    for container in [plain, compressed] {
        let payload = formats::msts_simisa::decode_simisa_container_limited(&container, body.len())
            .expect("fuzz oracle: generated SIMISA");
        assert_eq!(payload.bytes, body.as_bytes(), "fuzz oracle: SIMISA bytes");
        assert!(payload.is_text, "fuzz oracle: SIMISA text classification");
        assert_eq!(payload.data_offset, 16, "fuzz oracle: SIMISA offset");
        assert_eq!(payload.token_offset, 0, "fuzz oracle: SIMISA token table");
        assert!(
            formats::msts_simisa::decode_simisa_container_limited(&container, body.len() - 1)
                .is_err(),
            "fuzz oracle: SIMISA decoded byte limit"
        );
    }
}

fn textures(input: &Input<'_>) {
    let (width, height) = (
        1 + input.byte(0) as usize % 16,
        1 + input.byte(1) as usize % 16,
    );
    let rgba = (0..width * height * 4)
        .map(|i| input.byte(i + 2))
        .collect::<Vec<_>>();
    // Real OR planar channel layout, not the project's synthetic @ACE header.
    let mut body = vec![0u8; 152];
    for (at, n) in [(0, 1u32), (8, width as u32), (12, height as u32), (20, 4)] {
        body[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    for kind in [3u64, 4, 5, 6] {
        body.extend(8u64.to_le_bytes());
        body.extend(kind.to_le_bytes());
    }
    body.extend(vec![0; height * 4]); // Authored scanline offset table.
    for y in 0..height {
        for channel in 0..4 {
            body.extend((0..width).map(|x| rgba[(y * width + x) * 4 + channel]));
        }
    }
    let mut bytes = b"SIMISA@@@@@@@@@@".to_vec();
    bytes.extend(body);
    let ace = openrailsrs_ace::AceFile::read_bytes_limited(&bytes, 4096)
        .expect("fuzz oracle: valid planar ACE");
    assert_eq!(ace.mip0, rgba, "fuzz oracle: ACE channel order and alpha");
    assert_eq!(
        (ace.width, ace.height),
        (width as u32, height as u32),
        "fuzz oracle: ACE size"
    );
    let dds = ace.to_dds().expect("fuzz oracle: ACE to DDS");
    let info = openrailsrs_ace::validate_dds(&dds, 4096).expect("fuzz oracle: generated DDS");
    assert_eq!(
        (info.width, info.height),
        (width as u32, height as u32),
        "fuzz oracle: DDS size"
    );
    assert_eq!(&dds[128..], rgba, "fuzz oracle: lossless DDS pixels");
    assert!(
        openrailsrs_ace::validate_dds(&dds[..dds.len() - 1], 4096).is_err(),
        "fuzz oracle: truncated DDS rejected"
    );
}

fn shapes(input: &Input<'_>) {
    let count = 1 + input.byte(0) as usize % 24;
    let points = (0..count)
        .map(|i| {
            [
                input.coordinate(i * 6 + 1),
                input.coordinate(i * 6 + 3),
                input.coordinate(i * 6 + 5),
            ]
        })
        .collect::<Vec<_>>();
    let mut binary_points = (count as u32).to_le_bytes().to_vec();
    let mut text_points = String::new();
    for [x, y, z] in &points {
        binary_points.extend(super::block(
            2,
            &[x.to_le_bytes(), y.to_le_bytes(), z.to_le_bytes()].concat(),
        ));
        text_points.push_str(&format!("( point {x} {y} {z} ) "));
    }
    let root = super::block(71, &super::block(7, &binary_points));
    let mut bytes = b"SIMISA@@@@@@@@@@JINX0s1b_____\r\n\r".to_vec();
    bytes.extend(root);
    let payload =
        formats::msts_simisa::decode_simisa_container_limited(&bytes, super::MAX_INPUT).unwrap();
    let binary = formats::shape_from_binary_payload(&payload).expect("fuzz oracle: binary points");
    let ast = formats::parse(&format!("( shape ( points {count} {text_points} ) )")).unwrap();
    let text = formats::ShapeFile::from_ast(&ast).expect("fuzz oracle: text points");
    assert_eq!(
        binary.points.len(),
        count,
        "fuzz oracle: binary point count"
    );
    assert_eq!(
        text.points, binary.points,
        "fuzz oracle: text/binary shape equivalence"
    );
    for (point, expected) in binary.points.iter().zip(points) {
        assert_eq!(
            [point.x, point.y, point.z],
            expected.map(f64::from),
            "fuzz oracle: point coordinates"
        );
    }
    assert!(
        formats::validate_shape_trilist_topology(&binary).is_ok(),
        "fuzz oracle: generated shape topology"
    );
}

fn terrain(input: &Input<'_>) {
    let n = 2 + input.byte(0) as usize % 16;
    let scale = [0.125, 0.25, 0.5, 1.][input.byte(1) as usize % 4];
    let floor = input.coordinate(2) as f64;
    let size = 1. + (input.byte(4) % 32) as f64;
    let params = formats::TerrainSamples {
        nsamples: n as u32,
        sample_floor: floor,
        sample_scale: scale,
        sample_size: size,
        ..Default::default()
    };
    let samples = (0..n * n)
        .map(|i| input.word(5 + i * 2))
        .collect::<Vec<_>>();
    let raw = samples
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect::<Vec<_>>();
    let grid = formats::read_y_raw_bytes(&raw, &params).expect("fuzz oracle: valid height grid");
    assert_eq!(grid.nsamples, n, "fuzz oracle: terrain dimensions");
    assert_eq!(grid.elevations.len(), n * n, "fuzz oracle: elevation count");
    for (actual, raw) in grid.elevations.iter().zip(&samples) {
        assert_eq!(
            *actual,
            (floor + *raw as f64 * scale) as f32,
            "fuzz oracle: elevation units"
        );
    }
    let (x, z) = (
        (input.byte(6) as usize) % (n - 1),
        (input.byte(7) as usize) % (n - 1),
    );
    let (u, v) = (input.byte(8) as f32 / 256., input.byte(9) as f32 / 256.);
    let h = |dx, dz| (floor + samples[(z + dz) * n + x + dx] as f64 * scale) as f32;
    // Independent barycentric weights for each of the four OR cell triangles.
    let expected = if x % 2 == z % 2 {
        if u > v {
            h(0, 0) * (1. - u) + h(1, 0) * (u - v) + h(1, 1) * v
        } else {
            h(0, 0) * (1. - v) + h(0, 1) * (v - u) + h(1, 1) * u
        }
    } else if u + v < 1. {
        h(0, 0) * (1. - u - v) + h(1, 0) * u + h(0, 1) * v
    } else {
        h(1, 1) * (u + v - 1.) + h(0, 1) * (1. - u) + h(1, 0) * (1. - v)
    };
    let actual = grid.sample_or_triangle(
        (x as f64 + u as f64) * size,
        (z as f64 + v as f64) * size,
        size,
    );
    assert!(
        (actual - expected).abs() <= 0.02,
        "fuzz oracle: triangle interpolation {actual} != {expected}"
    );
    let flags = (0..n * n).map(|i| input.byte(10 + i)).collect::<Vec<_>>();
    let feature =
        formats::read_f_raw_bytes(flags.clone(), &params).expect("fuzz oracle: valid flags");
    assert_eq!(
        feature.hidden_count(),
        flags.iter().filter(|b| **b & 4 != 0).count(),
        "fuzz oracle: hidden flags"
    );
    assert_eq!(
        feature.is_vertex_hidden(x, z),
        flags[z * n + x] & 4 != 0,
        "fuzz oracle: flag coordinates"
    );
    assert!(
        formats::read_y_raw_bytes(&raw[..raw.len() - 1], &params).is_err(),
        "fuzz oracle: truncated heights"
    );
    let mesh = formats::build_patch_mesh_data_ex(
        &grid,
        size,
        0,
        0,
        None,
        Some(&feature),
        input.byte(11) & 1 != 0,
    );
    assert_eq!(mesh.positions.len(), 289, "fuzz oracle: patch vertices");
    assert_eq!(mesh.normals.len(), 289, "fuzz oracle: patch normals");
    assert_eq!(mesh.uvs.len(), 289, "fuzz oracle: patch UVs");
    assert!(
        mesh.indices.len().is_multiple_of(3),
        "fuzz oracle: triangle index groups"
    );
    assert!(
        mesh.indices
            .iter()
            .all(|i| (*i as usize) < mesh.positions.len()),
        "fuzz oracle: index bounds"
    );
    for (i, position) in mesh.positions.iter().enumerate() {
        assert_eq!(
            *position,
            [
                (i % 17) as f32 * size as f32,
                grid.elevations[(i / 17).min(n - 1) * n + (i % 17).min(n - 1)],
                (i / 17) as f32 * size as f32
            ],
            "fuzz oracle: mesh position"
        );
    }
    assert!(
        mesh.normals.iter().flatten().all(|v| v.is_finite()),
        "fuzz oracle: finite normals"
    );
}

fn reference() -> &'static serde_json::Value {
    static DATA: OnceLock<serde_json::Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../oracles/openrails-signals.json")).unwrap()
    })
}

fn sigscript(input: &Input<'_>) {
    use openrailsrs_track::sigscript::{SignalContext, SignalProgram, aggregate_signal_aspects};
    let rows = reference()["aggregate"].as_array().unwrap();
    let row = &rows[input.word(0) as usize % rows.len()];
    let n = |key: &str| row[key].as_u64().unwrap() as u8;
    let function = n("function");
    for (most, key) in [(false, "least"), (true, "most")] {
        let actual =
            aggregate_signal_aspects([(function, n("a")), (function, n("b"))], function, most);
        assert_eq!(
            actual,
            n(key),
            "fuzz oracle: captured OR signal aggregation"
        );
    }
    let aspect = input.byte(2) % 8;
    let source = format!(
        "if (ENABLED && ROUTE_SET() && BLOCK_STATE()==BLOCK_CLEAR) {{STATE={aspect};}} else {{STATE=SIGASP_STOP;}} DRAW_STATE=DEF_DRAW_STATE(STATE);"
    );
    let p = SignalProgram::compile(&source).expect("fuzz oracle: generated signal script");
    let c = SignalContext {
        enabled: input.byte(3) & 1 != 0,
        route_set: input.byte(3) & 2 != 0,
        block_clear: input.byte(3) & 4 != 0,
        junction_obstructed: input.byte(3) & 8 != 0,
        ..Default::default()
    };
    let expected = if c.enabled && c.route_set && c.block_clear && !c.junction_obstructed {
        aspect
    } else {
        0
    };
    let result = p.evaluate(c).expect("fuzz oracle: signal evaluation");
    assert_eq!(result.aspect, expected, "fuzz oracle: signal truth table");
    assert_eq!(
        result.draw_state, c.draw_states[expected as usize],
        "fuzz oracle: draw state mapping"
    );
}

fn multiplayer(input: &Input<'_>) {
    use openrailsrs_game::multiplayer::{
        Authority, ClientMessage, DriverControls, Hello, MAX_REQUEST_BYTES, PROTOCOL_VERSION,
        RemoteCommand, Role, Secret, ServerMessage, TrainInfo,
        transport::{decode_frame, encode},
    };
    let controls = DriverControls {
        throttle: input.byte(0) as f64 / 255.,
        train_brake: input.byte(1) as f64 / 255.,
        independent_brake: Some(input.byte(2) as f64 / 255.),
        direction: [0., 0.5, 1.][input.byte(3) as usize % 3],
        headlights: input.byte(4) % 3,
        cab_light: input.byte(5) & 1 != 0,
        wipers: input.byte(5) & 2 != 0,
        horn: input.byte(5) & 4 != 0,
    };
    let role = if input.byte(6) & 1 == 0 {
        Role::Driver
    } else {
        Role::Spectator
    };
    let mut authority =
        Authority::new(Secret("owned-fuzz-room".into()), "owned-content".into()).unwrap();
    let trains = [TrainInfo {
        id: "own".into(),
        steam: false,
        cars: 1,
        departed: false,
    }];
    let welcome = authority
        .connect(
            1,
            Hello {
                version: PROTOCOL_VERSION,
                room: Secret("owned-fuzz-room".into()),
                identity: "own-driver".into(),
                credential: Secret("own-credential".into()),
                content_id: "owned-content".into(),
                role,
                train: if role == Role::Driver {
                    Some("own".into())
                } else {
                    None
                },
            },
            &trains,
        )
        .unwrap();
    let ServerMessage::Welcome { epoch, lease, .. } = welcome else {
        unreachable!()
    };
    let message = ClientMessage::Command {
        epoch,
        lease,
        sequence: 1,
        action: RemoteCommand::Drive { controls },
    };
    let encoded = encode(&message, MAX_REQUEST_BYTES).unwrap();
    let split = (input.byte(7) as usize) % encoded.len();
    assert!(
        decode_frame::<ClientMessage>(&encoded[..split], MAX_REQUEST_BYTES)
            .unwrap()
            .is_none(),
        "fuzz oracle: incomplete frame"
    );
    let (decoded, used) = decode_frame::<ClientMessage>(&encoded, MAX_REQUEST_BYTES)
        .unwrap()
        .unwrap();
    assert_eq!(used, encoded.len(), "fuzz oracle: complete frame length");
    assert_eq!(
        serde_json::to_value(&decoded).unwrap(),
        serde_json::to_value(&message).unwrap(),
        "fuzz oracle: framed controls"
    );
    let ClientMessage::Command { action, .. } = decoded else {
        unreachable!()
    };
    let mut applied = 0;
    let ack = authority.command(1, epoch, lease, 1, action.clone(), &trains, |_, _| {
        applied += 1;
        Ok(())
    });
    let ServerMessage::Ack {
        accepted,
        processed,
        ..
    } = ack
    else {
        unreachable!()
    };
    assert!(processed, "fuzz oracle: processed valid envelope");
    assert_eq!(
        accepted,
        role == Role::Driver,
        "fuzz oracle: role permissions"
    );
    assert_eq!(
        applied,
        usize::from(role == Role::Driver),
        "fuzz oracle: exactly one application"
    );
    let _ = authority.command(1, epoch, lease, 1, action.clone(), &trains, |_, _| {
        applied += 1;
        Ok(())
    });
    assert_eq!(
        applied,
        usize::from(role == Role::Driver),
        "fuzz oracle: duplicate command replay"
    );
    let ack = authority.command(
        1,
        epoch.wrapping_add(1),
        lease,
        2,
        action,
        &trains,
        |_, _| {
            applied += 1;
            Ok(())
        },
    );
    assert!(
        matches!(
            ack,
            ServerMessage::Ack {
                accepted: false,
                processed: false,
                ..
            }
        ),
        "fuzz oracle: obsolete epoch rejected"
    );
    assert_eq!(
        applied,
        usize::from(role == Role::Driver),
        "fuzz oracle: stale command never applied"
    );
}
