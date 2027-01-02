//! The dialect seam, proven: a second dialect the adapter has
//! never seen (a toy CSV track) decodes into the same IR and
//! emits through the same emitter, untouched. This is the shape
//! a Blender movie-clip dialect or a COLMAP dialect will take:
//! implement `Dialect`, register one line in `registry()`, done.

use camera_track_adapter::dialect::{DecodeError, Dialect};
use camera_track_adapter::emit::{Rate, emit};
use camera_track_adapter::track::{CameraStatics, CameraTrack, CloudData, FrameSample};

struct CsvDialect;

impl Dialect for CsvDialect {
    fn name(&self) -> &'static str {
        "toy-csv"
    }

    fn sniff(&self, text: &str) -> bool {
        text.starts_with("frame,lens,tx,ty,tz")
    }

    fn decode(&self, text: &str, name: &str) -> Result<CameraTrack, DecodeError> {
        let mut frames = Vec::new();
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() != 5 {
                return Err(DecodeError::new("TOY-CSV-ARITY", "bad row"));
            }
            let parse = |s: &str| {
                s.parse::<f64>()
                    .map_err(|_| DecodeError::new("TOY-CSV-NUMBER", "bad number"))
            };
            let frame: i64 = fields[0]
                .parse()
                .map_err(|_| DecodeError::new("TOY-CSV-NUMBER", "bad frame"))?;
            let mut matrix = [[0.0; 4]; 4];
            // Authored layout, flip rotation, translation in row 4.
            matrix[0][0] = 1.0;
            matrix[1][1] = -1.0;
            matrix[2][2] = -1.0;
            matrix[3] = [parse(fields[2])?, parse(fields[3])?, parse(fields[4])?, 1.0];
            frames.push(FrameSample {
                frame,
                lens: parse(fields[1])?,
                matrix_rows: matrix,
            });
        }
        Ok(CameraTrack {
            name: name.to_string(),
            dialect: "toy-csv",
            header_notes: Vec::new(),
            helper: None,
            statics: CameraStatics {
                lens: 35.0,
                shift_x: 0.0,
                shift_y: 0.0,
                clip_start: 0.1,
                clip_end: 1000.0,
            },
            frames,
            cloud: CloudData {
                vertices: Vec::new(),
                present: false,
                parsed: false,
                span: None,
                sha256: String::new(),
            },
        })
    }
}

#[test]
fn a_second_dialect_plugs_in_without_touching_the_emitter() {
    let dialect = CsvDialect;
    let text = "frame,lens,tx,ty,tz\n0,40.0,0.0,-0.9,1.0\n1,40.5,0.1,-0.85,0.98\n";
    assert!(dialect.sniff(text));
    let track = dialect.decode(text, "toy").expect("toy dialect decodes");
    let (doc, report) = emit(&track, Rate { num: 24, den: 1 }).expect("the same emitter emits");
    assert_eq!(report.dialect, "toy-csv");
    assert_eq!(report.frames, 2);
    assert!(doc.get("freeze").is_some());
}
