//! What Bambu Lab's printers and Bambu Connect open: the orders in a zip, with a few papers around them.
//! The format is not published. What goes in each paper comes from two projects with an MIT licence, bambox and
//! Kiri:Moto, see NOTICE.md. Not opened yet with Bambu Connect, nor printed.
use crate::{
    gcode::{area, Plastic, Print, Printer, Talk},
    mesh::Tri,
    picture,
    plan::{How, Plan},
};
use md5::{Digest, Md5};
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

/// The version of the format, as Bambu Studio numbers it. Bambu Connect wants one.
const FORMAT: &str = "02.05.00.66";
/// An AMS has four places, and there is the spool outside.
const PLACES: usize = 5;

pub fn pack(
    print: &Print,
    plans: &[Plan],
    pieces: &[Vec<Tri>],
    how: &How,
    printer: &Printer,
    plastic: &Plastic,
) -> Result<Vec<u8>, String> {
    let Talk::Bambu(model) = printer.talk else { return Err(format!("{} does not use these files", printer.name)) };
    let sizes: Vec<_> = plans.iter().map(|p| p.size).collect();
    let (lo, hi) = area(&print.places, &sizes);
    let supports = plans.iter().any(|p| {
        let mut lines = p.layers.iter().flat_map(|l| l.parts.iter().flatten());
        lines.any(|l| l.kind == crate::plan::Kind::Support)
    });
    let each = |v: &str| vec![v.to_string(); PLACES];
    let (ones, zeros) = (each("1").join(" "), each("0").join(" "));
    let big = picture::png(pieces, &print.places, 512)?;
    let small = picture::png(pieces, &print.places, 128)?;
    let md5: String = Md5::digest(&print.gcode).iter().map(|b| format!("{b:02X}")).collect();

    let settings = serde_json::json!({
        "name": "project_settings",
        "from": "project",
        "version": FORMAT,
        "printer_model": printer.name,
        "printer_settings_id": format!("{} 0.4 nozzle", printer.name),
        "printer_technology": "FFF",
        "printer_variant": "0.4",
        "nozzle_diameter": ["0.4"],
        "printable_height": printer.bed[2].to_string(),
        "curr_bed_type": "Textured PEI Plate",
        "layer_height": how.height.to_string(),
        "initial_layer_print_height": how.height.to_string(),
        "line_width": how.line.to_string(),
        "wall_loops": how.walls.to_string(),
        "sparse_infill_density": format!("{:.0}%", how.fill * 100.),
        "enable_support": if supports { "1" } else { "0" },
        "filament_type": each(plastic.name),
        "filament_colour": each("#F2F2F0"),
        "filament_diameter": each("1.75"),
        "filament_density": each(&format!("{:.2}", plastic.density * 1e3)),
        "filament_ids": each("GFL99"),
        "nozzle_temperature": each(&plastic.nozzle.to_string()),
        "nozzle_temperature_initial_layer": each(&plastic.nozzle.to_string()),
        "textured_plate_temp": each(&plastic.bed.to_string()),
        "textured_plate_temp_initial_layer": each(&plastic.bed.to_string()),
    });
    let objects = print.places.iter().zip(&sizes).enumerate().map(|(i, (p, s))| {
        serde_json::json!({
            "area": s[0] * s[1], "bbox": [p.x, p.y, p.x + s[0], p.y + s[1]], "id": i + 1,
            "layer_height": how.height, "name": format!("piece {}", i + 1),
        })
    });
    let plate = serde_json::json!({
        "bbox_all": [lo.x, lo.y, hi.x, hi.y],
        "bbox_objects": objects.collect::<Vec<_>>(),
        "bed_type": "textured_plate",
        "filament_colors": ["#F2F2F0"],
        "filament_ids": [0],
        "first_extruder": 0,
        "is_seq_print": false,
        "nozzle_diameter": 0.4,
        "version": 2,
    });

    let model_settings = paper(&format!(
        "<config>\n  <plate>\n{}  </plate>\n</config>\n",
        keys(&[
            ("plater_id", "1"),
            ("plater_name", ""),
            ("locked", "false"),
            ("filament_map_mode", "Auto For Flush"),
            ("filament_maps", &ones),
            ("filament_volume_maps", &zeros),
            ("gcode_file", "Metadata/plate_1.gcode"),
            ("thumbnail_file", "Metadata/plate_1.png"),
            ("thumbnail_no_light_file", "Metadata/plate_no_light_1.png"),
            ("top_file", "Metadata/top_1.png"),
            ("pick_file", "Metadata/pick_1.png"),
            ("pattern_bbox_file", "Metadata/plate_1.json"),
        ])
    ));
    let slice_info = paper(&format!(
        "<config>\n  <header>\n    <header_item key=\"X-BBL-Client-Type\" value=\"slicer\"/>\n    \
         <header_item key=\"X-BBL-Client-Version\" value=\"{FORMAT}\"/>\n  </header>\n  <plate>\n{}    \
         <filament id=\"1\" tray_info_idx=\"GFL99\" type=\"{}\" color=\"#F2F2F0\" used_m=\"{:.2}\" used_g=\"{:.2}\" \
         used_for_object=\"true\" used_for_support=\"{supports}\" group_id=\"0\" nozzle_diameter=\"0.40\" \
         volume_type=\"Standard\"/>\n  </plate>\n</config>\n",
        keys(&[
            ("index", "1"),
            ("extruder_type", "0"),
            ("nozzle_volume_type", "0"),
            ("printer_model_id", model),
            ("nozzle_diameters", "0.4"),
            ("timelapse_type", "0"),
            ("prediction", &format!("{:.0}", print.seconds)),
            ("weight", &format!("{:.2}", print.grams)),
            ("outside", "false"),
            ("support_used", &supports.to_string()),
            ("label_object_enabled", "false"),
            ("filament_maps", &ones),
            ("limit_filament_maps", &zeros),
        ]),
        plastic.name,
        print.long / 1e3,
        print.grams,
    ));
    let model_file = paper(
        "<model unit=\"millimeter\" xml:lang=\"en-US\" \
         xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" \
         xmlns:BambuStudio=\"http://schemas.bambulab.com/package/2021\">\n \
         <metadata name=\"Application\">Kode Emu</metadata>\n \
         <metadata name=\"BambuStudio:3mfVersion\">1</metadata>\n \
         <resources>\n </resources>\n <build/>\n</model>\n",
    );
    const OPC: &str = "http://schemas.openxmlformats.org/package/2006";
    const BBL: &str = "http://schemas.bambulab.com/package/2021";
    let types = paper(&format!(
        "<Types xmlns=\"{OPC}/content-types\">\n \
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n \
         <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n \
         <Default Extension=\"png\" ContentType=\"image/png\"/>\n \
         <Default Extension=\"gcode\" ContentType=\"text/x.gcode\"/>\n</Types>\n"
    ));
    let rels = links(&[
        ("/3D/3dmodel.model", "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel".into()),
        ("/Metadata/plate_1.png", format!("{OPC}/relationships/metadata/thumbnail")),
        ("/Metadata/plate_1.png", format!("{BBL}/cover-thumbnail-middle")),
        ("/Metadata/plate_1_small.png", format!("{BBL}/cover-thumbnail-small")),
    ]);
    let gcode_link = links(&[("/Metadata/plate_1.gcode", format!("{BBL}/gcode"))]);

    let text = |v: &serde_json::Value| serde_json::to_vec_pretty(v).map_err(|e| e.to_string());
    let files: [(&str, &[u8]); 15] = [
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", model_file.as_bytes()),
        ("Metadata/plate_1.png", &big),
        ("Metadata/plate_1_small.png", &small),
        ("Metadata/plate_no_light_1.png", &big),
        ("Metadata/top_1.png", &big),
        ("Metadata/pick_1.png", &big),
        ("Metadata/plate_1.json", &text(&plate)?),
        ("Metadata/project_settings.config", &text(&settings)?),
        ("Metadata/model_settings.config", model_settings.as_bytes()),
        ("Metadata/_rels/model_settings.config.rels", gcode_link.as_bytes()),
        ("Metadata/slice_info.config", slice_info.as_bytes()),
        ("Metadata/plate_1.gcode.md5", md5.as_bytes()),
        ("Metadata/plate_1.gcode", print.gcode.as_bytes()),
    ];
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let how = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in files {
        zip.start_file(name, how).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// The link that opens the file in Bambu Connect, where a person sends it.
pub fn link(path: &str, name: &str) -> String {
    let safe = |t: &str| {
        let each = t.bytes().map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        });
        each.collect::<String>()
    };
    format!("bambu-connect://import-file?path={}&name={}&version=1.0.0", safe(path), safe(name))
}

fn paper(inside: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{inside}")
}

fn keys(all: &[(&str, &str)]) -> String {
    all.iter().map(|(k, v)| format!("    <metadata key=\"{k}\" value=\"{v}\"/>\n")).collect()
}

fn links(all: &[(&str, String)]) -> String {
    let each = all
        .iter()
        .enumerate()
        .map(|(i, (to, what))| format!(" <Relationship Target=\"{to}\" Id=\"rel-{}\" Type=\"{what}\"/>\n", i + 1));
    paper(&format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n{}</Relationships>\n",
        each.collect::<String>()
    ))
}
