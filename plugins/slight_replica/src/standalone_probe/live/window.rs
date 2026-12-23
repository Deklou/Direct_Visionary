//! Optional training measurement. A delayed update is eligible only after a
//! sample from its own client, generation, motion and fighter on this tick.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub kind: i32,
    pub motion: u64,
    #[serde(default)]
    pub bones: Vec<u64>,
    pub after: Option<Trigger>,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub generation: u64,
    pub frame: u16,
}

#[derive(Clone, Copy)]
pub struct Sample {
    pub client: u64,
    pub generation: u64,
    pub kind: i32,
    pub motion: u64,
    pub frame: f32,
    pub stopped: bool,
}

impl Watch {
    pub fn parse(msg: &serde_json::Value) -> Result<Option<Self>, String> {
        let Some(value) = msg.get("measure_v1") else {
            return Ok(None);
        };
        let request: Self =
            serde_json::from_value(value.clone()).map_err(|_| "invalid training measurement")?;
        if !(0..=127).contains(&request.kind)
            || !(1..=0xffffffffff).contains(&request.motion)
            || request.bones.len() > 8
            || request
                .bones
                .iter()
                .enumerate()
                .any(|(i, b)| !(1..=0xffffffffff).contains(b) || request.bones[..i].contains(b))
            || request.after.is_some_and(|t| {
                !(1..=600).contains(&t.frame)
                    || t.generation == 0
                    || t.generation >= msg["generation"].as_u64().unwrap_or(0)
            })
        {
            return Err("invalid measurement window".into());
        }
        Ok(Some(request))
    }

    pub fn ready(
        &self,
        client: u64,
        active: u64,
        sample: Option<Sample>,
    ) -> Result<bool, &'static str> {
        let Some(trigger) = self.after else {
            return Ok(true);
        };
        if active != trigger.generation {
            return Err("inactive measurement generation");
        }
        Ok(sample.is_some_and(|s| {
            s.client == client
                && s.generation == active
                && s.kind == self.kind
                && s.motion == self.motion
                && !s.stopped
                && s.frame.is_finite()
                && s.frame >= 0.
                && s.frame.round() == f32::from(trigger.frame - 1)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn t05_only_the_requested_frame_can_release_a_prepared_edit() {
        let w = Watch::parse(&json!({"generation":8,"measure_v1":{"kind":81,"motion":9,
            "bones":[111,222],"after":{"generation":7,"frame":3}}}))
        .unwrap()
        .unwrap();
        let s = Sample {
            client: 1,
            generation: 7,
            kind: 81,
            motion: 9,
            frame: 2.,
            stopped: false,
        };
        assert_eq!(w.ready(1, 7, Some(s)), Ok(true));
        for other in [
            Sample { client: 2, ..s },
            Sample { generation: 6, ..s },
            Sample { kind: 3, ..s },
            Sample { motion: 8, ..s },
            Sample { stopped: true, ..s },
            Sample { frame: 1., ..s },
            Sample { frame: 3., ..s },
            Sample {
                frame: f32::NAN,
                ..s
            },
        ] {
            assert_eq!(w.ready(1, 7, Some(other)), Ok(false));
        }
        assert_eq!(w.ready(1, 7, None), Ok(false));
        assert!(w.ready(1, 8, Some(s)).is_err());
    }

    #[test]
    fn t05_ordinary_edits_are_immediate_and_invalid_watches_fail_closed() {
        assert!(Watch::parse(&json!({})).unwrap().is_none());
        let ordinary = json!({"measure_v1":{"kind":1,"motion":2}});
        assert_eq!(
            Watch::parse(&ordinary).unwrap().unwrap().ready(1, 0, None),
            Ok(true)
        );
        for field in [
            json!({"bones":[1,1]}),
            json!({"bones":[1,2,3,4,5,6,7,8,9]}),
            json!({"motion":0}),
            json!({"kind":-1}),
            json!({"extra":true}),
            json!({"after":{"generation":2,"frame":0}}),
            json!({"after":{"generation":3,"frame":1}}),
        ] {
            let mut bad = ordinary.clone();
            bad["generation"] = json!(3);
            bad["measure_v1"]
                .as_object_mut()
                .unwrap()
                .extend(field.as_object().unwrap().clone());
            assert!(Watch::parse(&bad).is_err());
        }
    }
}
