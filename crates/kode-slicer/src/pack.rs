//! What Bambu Lab's printers and Bambu Connect open: the orders in a zip, with a few papers around them.
//! The format is not published. What goes in each paper comes from two projects with an MIT licence, bambox and
//! Kiri:Moto, see NOTICE.md. Bambu Connect 2.7.1 beta opens the P1S one; none has been printed.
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
    plans: &[&Plan],
    pieces: &[&[Tri]],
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

    // Not all that Bambu Studio writes, but what says which printer, plate and plastic it is for, and how it was made.
    const COLOUR: &str = "#F2F2F0";
    let temperature = plastic.nozzle.to_string();
    let plate = plastic.bed.to_string();
    let mut settings = serde_json::json!({
        "name": "project_settings",
        "from": "project",
        "version": FORMAT,
        "printer_model": printer.name,
        "printer_settings_id": format!("{} 0.4 nozzle", printer.name),
        // Without this list Bambu Connect's window goes blank (TypeError, "reading 'map'").
        "print_compatible_printers": [format!("{} 0.4 nozzle", printer.name)],
        "upward_compatible_machine": [],
        "printer_technology": "FFF",
        "printer_structure": if printer.corner_out[0] > 0. { "corexy" } else { "i3" },
        "printer_variant": "0.4",
        "printer_notes": "",
        "printer_extruder_id": ["1"],
        "printer_extruder_variant": ["Direct Drive Standard"],
        "print_settings_id": format!("Kode Emu {} mm", how.height),
        "print_extruder_id": ["1"],
        "print_extruder_variant": ["Direct Drive Standard"],
        "extruder_type": ["Direct Drive"],
        "extruder_variant_list": ["Direct Drive Standard"],
        "extruder_offset": ["0x0"],
        "extruder_colour": ["#018001"],
        "extruder_ams_count": ["1#0|4#0", "1#0|4#0"],
        "physical_extruder_map": ["0"],
        "master_extruder_id": "1",
        "single_extruder_multi_material": "1",
        "nozzle_diameter": ["0.4"],
        "nozzle_type": ["stainless_steel"],
        "nozzle_volume_type": ["Standard"],
        "default_nozzle_volume_type": ["Standard"],
        "printable_area": square(printer.bed[0], printer.bed[1]),
        "printable_height": printer.bed[2].to_string(),
        "bed_exclude_area": square(printer.corner_out[0], printer.corner_out[1]),
        "curr_bed_type": "Textured PEI Plate",
        "gcode_flavor": "marlin",
        "layer_height": how.height.to_string(),
        "initial_layer_print_height": how.height.to_string(),
        "line_width": how.line.to_string(),
        "wall_loops": how.walls.to_string(),
        "sparse_infill_density": format!("{:.0}%", how.fill * 100.),
        "sparse_infill_pattern": "gyroid",
        "enable_support": if supports { "1" } else { "0" },
        "enable_prime_tower": "0",
        "print_sequence": "by layer",
        "spiral_mode": "0",
        "timelapse_type": "0",
        "filament_map_mode": "Auto For Flush",
        "filament_self_index": (1..=PLACES).map(|i| i.to_string()).collect::<Vec<_>>(),
        "flush_multiplier": ["1"],
        "flush_volumes_matrix": vec!["0"; PLACES * PLACES],
        "flush_volumes_vector": vec!["140"; PLACES * 2],
    });
    let density = format!("{:.2}", plastic.density * 1e3);
    for (key, value) in [
        ("filament_type", plastic.name),
        ("filament_vendor", "Generic"),
        ("filament_settings_id", "Generic PLA"),
        ("filament_ids", "GFL99"),
        ("filament_colour", COLOUR),
        ("filament_multi_colour", COLOUR),
        ("filament_colour_type", "0"),
        ("default_filament_colour", ""),
        ("filament_diameter", "1.75"),
        ("filament_density", &density),
        ("filament_cost", "0"),
        ("filament_is_support", "0"),
        ("filament_soluble", "0"),
        ("filament_map", "1"),
        ("filament_extruder_variant", "Direct Drive Standard"),
        ("nozzle_temperature", &temperature),
        ("nozzle_temperature_initial_layer", &temperature),
        ("nozzle_temperature_range_low", "190"),
        ("nozzle_temperature_range_high", "240"),
        ("textured_plate_temp", &plate),
        ("textured_plate_temp_initial_layer", &plate),
        ("hot_plate_temp", &plate),
        ("hot_plate_temp_initial_layer", &plate),
        // The same plastic on the other plates, as its maker says.
        ("cool_plate_temp", "35"),
        ("cool_plate_temp_initial_layer", "35"),
        ("supertack_plate_temp", "45"),
        ("supertack_plate_temp_initial_layer", "45"),
        ("eng_plate_temp", "0"),
        ("eng_plate_temp_initial_layer", "0"),
    ] {
        settings[key] = each(value).into();
    }
    let boxes = print.places.iter().zip(&sizes).enumerate().map(|(i, (p, s))| {
        serde_json::json!({
            "area": s[0] * s[1], "bbox": [p.x, p.y, p.x + s[0], p.y + s[1]], "id": i + 1,
            "layer_height": how.height, "name": format!("piece {}", i + 1),
        })
    });
    let plate = serde_json::json!({
        "bbox_all": [lo.x, lo.y, hi.x, hi.y],
        "bbox_objects": boxes.collect::<Vec<_>>(),
        "bed_type": "textured_plate",
        "filament_colors": [COLOUR],
        "filament_ids": [0],
        "first_extruder": 0,
        "first_layer_time": print.first,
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
    let named =
        (1..=sizes.len()).map(|i| format!("    <object identify_id=\"{i}\" name=\"piece {i}\" skipped=\"false\"/>\n"));
    let objects: String = named.collect();
    let slice_info = paper(&format!(
        "<config>\n  <header>\n    <header_item key=\"X-BBL-Client-Type\" value=\"slicer\"/>\n    \
         <header_item key=\"X-BBL-Client-Version\" value=\"{FORMAT}\"/>\n  </header>\n  <plate>\n{}{objects}    \
         <filament id=\"1\" tray_info_idx=\"GFL99\" type=\"{}\" color=\"{COLOUR}\" used_m=\"{:.2}\" used_g=\"{:.2}\" \
         used_for_object=\"true\" used_for_support=\"{supports}\" group_id=\"0\" nozzle_diameter=\"0.40\" \
         volume_type=\"Standard\"/>\n    \
         <layer_filament_lists>\n      <layer_filament_list filament_list=\"0\" layer_ranges=\"0 {}\"/>\n    \
         </layer_filament_lists>\n  </plate>\n</config>\n",
        keys(&[
            ("index", "1"),
            ("extruder_type", "0"),
            ("nozzle_volume_type", "0"),
            ("printer_model_id", model),
            ("nozzle_diameters", "0.4"),
            ("timelapse_type", "0"),
            ("prediction", &format!("{:.0}", print.seconds)),
            ("weight", &format!("{:.2}", print.grams)),
            ("first_layer_time", &format!("{:.2}", print.first)),
            ("outside", "false"),
            ("support_used", &supports.to_string()),
            ("label_object_enabled", "false"),
            ("filament_maps", &ones),
            ("limit_filament_maps", &zeros),
        ]),
        plastic.name,
        print.long / 1e3,
        print.grams,
        print.layers - 1,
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
    let order = serde_json::json!({ "plate_1": { "sequence": [1] } });
    let files: [(&str, &[u8]); 16] = [
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", model_file.as_bytes()),
        ("Metadata/plate_1.png", &big),
        ("Metadata/plate_1_small.png", &small),
        ("Metadata/plate_no_light_1.png", &big),
        ("Metadata/top_1.png", &big),
        ("Metadata/pick_1.png", &big),
        ("Metadata/plate_1.json", &text(&plate)?),
        ("Metadata/filament_sequence.json", &text(&order)?),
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

/// Its corners, or none if it has no size.
fn square(x: f64, y: f64) -> Vec<String> {
    let corners = [(0., 0.), (x, 0.), (x, y), (0., y)];
    corners.iter().filter(|_| x > 0.).map(|(x, y)| format!("{x}x{y}")).collect()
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
