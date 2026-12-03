//! Checks every driver in `drivers/`: it loads, its samples read as they say, the simulated
//! scale and the reader agree (round trip), and identification picks only its own scale.

use std::path::PathBuf;
use std::sync::Arc;

use weighing_scale_engine::{
    Driver, ParseError, Parser, Reading, Rule, ScaleState, Session, SimulatedPort, bytes, quantize,
};

fn drivers() -> Vec<(String, Arc<Driver>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../drivers");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("drivers/ exists") {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".json") || name.ends_with(".schema.json") {
            continue;
        }
        let json = std::fs::read_to_string(&path).unwrap();
        let driver = Driver::from_json(&json).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            format!("{}.json", driver.id()),
            name,
            "the file must be named after the driver id"
        );
        out.push((name, Arc::new(driver)));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(!out.is_empty());
    out
}

fn error_kind(e: &ParseError) -> &'static str {
    match e {
        ParseError::Unrecognized { .. } => "unrecognized",
        ParseError::Checksum { .. } => "checksum",
        ParseError::BadWeight { .. } => "badWeight",
    }
}

#[test]
fn samples_read_as_documented() {
    for (name, d) in drivers() {
        assert!(!d.def.samples.is_empty(), "{name}: add at least one sample");
        for s in &d.def.samples {
            let frame = bytes::from_text(&s.frame).unwrap();
            let shown = bytes::show(&frame);
            let result = d.parse_frame(&frame);
            let e = &s.expect;
            if let Some(kind) = &e.error {
                let err = result.expect_err(&format!("{name} {shown}: should fail"));
                assert_eq!(error_kind(&err), kind, "{name} {shown}");
                continue;
            }
            let r = result.unwrap_or_else(|err| panic!("{name} {shown}: {err}"));
            if e.no_weight {
                assert!(r.weight.is_none(), "{name} {shown}: should have no weight");
            }
            if let Some(kg) = e.weight_kg {
                let w = r
                    .weight
                    .as_ref()
                    .unwrap_or_else(|| panic!("{name} {shown}: no weight"));
                assert!(
                    (w.kg - kg).abs() < 1e-9,
                    "{name} {shown}: {} kg, expected {kg}",
                    w.kg
                );
            }
            let checks = [
                ("stable", e.stable, r.stable),
                ("overload", e.overload, r.overload),
                ("negative", e.negative, r.negative),
                ("zero", e.zero, r.zero),
                ("net", e.net, r.net),
            ];
            for (flag, want, have) in checks {
                if let Some(want) = want {
                    assert_eq!(have, want, "{name} {shown}: {flag}");
                }
            }
            if let Some(resp) = &e.response {
                assert_eq!(&r.response, resp, "{name} {shown}");
            }
            // The same frame through the framing gives the same reading.
            let mut p = Parser::new();
            let got: Vec<_> = p.push(&d, &frame).into_iter().collect();
            assert_eq!(got, vec![Ok(r)], "{name} {shown}: framing");
        }
    }
}

fn states(d: &Driver) -> Vec<ScaleState> {
    let sim = d.def.simulation.as_ref().unwrap();
    vec![
        ScaleState::measure(sim, 1.234, 0.0, true),
        ScaleState::measure(sim, 0.5, 0.0, false),
        ScaleState::measure(sim, 0.0, 0.0, true),
        ScaleState::measure(sim, 0.2, 0.22, true),
        ScaleState::measure(sim, sim.capacity_kg + 1.0, 0.0, false),
        ScaleState::measure(sim, sim.capacity_kg * 0.9, 0.3, true),
    ]
}

/// Compares only what the matched response can tell.
fn agrees(d: &Driver, state: &ScaleState, r: &Reading) -> Result<(), String> {
    let resp = d
        .def
        .responses
        .iter()
        .find(|x| x.name == r.response)
        .unwrap();
    if resp.weight.is_some() {
        let kg = r.weight.as_ref().unwrap().kg;
        if (kg - state.weight_kg).abs() > 1e-6 {
            return Err(format!("weight {kg} vs state {}", state.weight_kg));
        }
    }
    let f = &resp.flags;
    let pairs = [
        ("stable", &f.stable, state.stable, r.stable),
        ("overload", &f.overload, state.overload, r.overload),
        ("negative", &f.negative, state.weight_kg < 0.0, r.negative),
        ("zero", &f.zero, state.zero, r.zero),
        ("net", &f.net, state.net, r.net),
    ];
    for (name, rule, want, have) in pairs {
        if matches!(rule, Some(Rule::Group(_))) && want != have {
            return Err(format!("{name}: state {want}, read {have}"));
        }
        if let Some(Rule::Const(c)) = rule
            && *c != want
            && name == "stable"
            && state.stable
        {
            return Err(format!("{name}: the response always says {c}"));
        }
    }
    Ok(())
}

#[test]
fn simulated_frames_read_back() {
    for (name, d) in drivers() {
        assert!(d.def.simulation.is_some(), "{name}: add a simulation");
        for state in states(&d) {
            let Some((frame, readable)) = d.simulate_detailed(&state) else {
                continue;
            };
            let shown = bytes::show(&frame);
            let results = Parser::new().push(&d, &frame);
            let ok: Vec<_> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
            if !readable {
                assert!(
                    ok.is_empty(),
                    "{name} {shown}: marked unreadable but it reads"
                );
                continue;
            }
            assert_eq!(ok.len(), 1, "{name} {shown} ({state:?}): {results:?}");
            agrees(&d, &state, ok[0]).unwrap_or_else(|e| panic!("{name} {shown} ({state:?}): {e}"));
        }
    }
}

#[test]
fn sessions_against_the_simulated_scale() {
    for (name, d) in drivers() {
        let sim = d.def.simulation.as_ref().unwrap();
        let state = ScaleState::measure(sim, 2.5, 0.0, true);
        let mut port = SimulatedPort::new(d.clone(), state);
        // Half a frame of noise first: the reader must find its feet.
        port.noise = b"7e".to_vec();
        let r = Session::new(d.clone())
            .read(&mut port)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let kg = r.weight.unwrap_or_else(|| panic!("{name}: no weight")).kg;
        assert!((kg - quantize(sim, 2.5)).abs() < 1e-9, "{name}: {kg}");
    }
}

#[test]
fn each_driver_identifies_only_its_scale() {
    let all = drivers();
    for (scale_name, scale) in &all {
        let state = ScaleState::measure(scale.def.simulation.as_ref().unwrap(), 1.0, 0.0, true);
        for (driver_name, driver) in &all {
            let mut port = SimulatedPort::new(scale.clone(), state);
            let found = Session::new(driver.clone()).identify(&mut port).unwrap();
            assert_eq!(
                found.is_some(),
                scale_name == driver_name,
                "driver {driver_name} on a {scale_name} scale: {found:?}"
            );
        }
    }
}
