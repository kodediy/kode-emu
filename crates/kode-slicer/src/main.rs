//! `kode-slicer [--printer voron-350|p1s|a1|a1-mini|FILE.json] [--reels PLA:RRGGBB,...] [--with 0,1,...] [try|use|strong] [--as-is] [--no-supports] [--look LAYER] OUT.gcode PIECE.3mf|PIECE.stl...`
use kode_slicer::{check, gcode, mesh, pack, plan, printer_file};
use rayon::prelude::*;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let (mut what, mut supports, mut as_is, mut looks, mut files) = (plan::Use::Use, true, false, vec![], vec![]);
    let (mut printer, mut file, mut reels, mut with) = (gcode::VORON_350, None, vec![], vec![]);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "try" => what = plan::Use::Try,
            "use" => what = plan::Use::Use,
            "strong" => what = plan::Use::Strong,
            "--printer" => {
                let name = args.next().unwrap_or_default();
                if name.ends_with(".json") {
                    let text = std::fs::read_to_string(&name).map_err(|e| format!("{name}: {e}"))?;
                    file = Some(printer_file::read(&text).map_err(|e| format!("{name}:\n{e}"))?);
                    continue;
                }
                let known = || gcode::PRINTERS.map(|p| p.0).join("|");
                let found = gcode::PRINTERS.into_iter().find(|p| p.0 == name);
                printer = found.ok_or_else(|| format!("--printer {}", known()))?.1;
            }
            // The plastic and the colour of each one in the box, and which of them each piece uses.
            "--reels" => {
                let one = |r: &str| {
                    let (name, colour) = r.split_once(':')?;
                    let colour = u32::from_str_radix(colour, 16).ok().filter(|_| colour.len() == 6)?;
                    Some((name.to_string(), [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8]))
                };
                let all = args.next().unwrap_or_default();
                reels = all.split(',').map(one).collect::<Option<Vec<_>>>().ok_or("--reels PLA:RRGGBB,...")?;
            }
            "--with" => {
                let all = args.next().unwrap_or_default();
                with =
                    all.split(',').map(str::parse).collect::<Result<Vec<usize>, _>>().map_err(|_| "--with 0,1,...")?;
            }
            "--as-is" => as_is = true,
            "--no-supports" => supports = false,
            "--look" => looks.push(args.next().and_then(|n| n.parse::<usize>().ok()).ok_or("--look LAYER")?),
            _ => files.push(a),
        }
    }
    if files.len() < 2 {
        return Err(
            "kode-slicer [--printer voron-350|p1s|a1|a1-mini|FILE.json] [--reels PLA:RRGGBB,...] [--with 0,1,...] [try|use|strong] [--as-is] [--no-supports] [--look LAYER] OUT PIECE.3mf|PIECE.stl...\n\
             OUT is a .gcode.3mf for a Bambu Lab, and a .gcode for the others"
                .into(),
        );
    }
    let out = files.remove(0);
    let how = plan::How { supports, ..plan::How::to(what) };
    let plastics = file.as_ref().map_or(vec![gcode::PLA], |f| f.plastics());
    let printer = file.as_ref().map_or(printer, |f| f.printer());
    let find = |name: &str| {
        let known = || plastics.iter().map(|p| p.name).collect::<Vec<_>>().join(", ");
        plastics.iter().find(|p| p.name == name).ok_or_else(|| format!("no {name} in this printer: {}", known()))
    };
    if reels.is_empty() {
        reels.push((plastics[0].name.to_string(), [242, 242, 240]));
    }
    let reels = reels.iter().map(|(name, colour)| Ok(gcode::Reel { plastic: find(name)?, colour: *colour }));
    let reels = reels.collect::<Result<Vec<_>, String>>()?;
    let plastic = reels[0].plastic;
    with.resize(files.len().max(with.len()), 0);
    let began = std::time::Instant::now();
    let pieces = files.iter().map(|f| {
        let read = if f.ends_with(".3mf") { mesh::read_3mf } else { mesh::read_stl };
        let t = read(&std::fs::read(f).map_err(|e| format!("{f}: {e}"))?)?;
        Ok(if as_is { t } else { plan::lay(&t) })
    });
    let pieces = pieces.collect::<Result<Vec<_>, String>>()?;
    let plans: Vec<_> = pieces.par_iter().map(|t| plan::plan(t, &how)).collect();
    let planned = began.elapsed();
    let plans: Vec<&plan::Plan> = plans.iter().collect();
    let shapes: Vec<&[mesh::Tri]> = pieces.iter().map(Vec::as_slice).collect();
    let print = gcode::write_reels(&plans, &how, &printer, &reels, &with)?;
    let file = match printer.talk {
        gcode::Talk::Klipper | gcode::Talk::Anycubic => print.gcode.clone().into_bytes(),
        gcode::Talk::Bambu(_) => pack::pack(&print, &plans, &shapes, &how, &printer, plastic)?,
    };
    std::fs::write(&out, file).map_err(|e| format!("{out}: {e}"))?;
    let took = began.elapsed();

    let tall = plans.iter().map(|p| p.layers.len()).max().unwrap_or(0);
    let shapes: Vec<geo::MultiPolygon> = (0..tall).map(|i| gcode::shape(&plans, &print.places, i)).collect();
    let (r, sheets) = check::check(&print.gcode, &shapes, how.height, printer.bed, printer.corner_out);
    let whole: f64 = pieces.iter().map(|t| mesh::volume(t)).sum::<f64>() * plastic.density;
    let size = plans.iter().map(|p| format!("{:.0}x{:.0}x{:.0}", p.size[0], p.size[1], p.size[2]));
    println!(
        "{out}: {} layers, {:.1} g ({:.1} thrown away; solid it would be {whole:.1}), {:.0} min, {} | plan {:.0} ms, all {:.0} ms",
        print.layers,
        print.grams,
        print.waste,
        print.seconds / 60.,
        size.collect::<Vec<_>>().join(" "),
        planned.as_secs_f64() * 1e3,
        took.as_secs_f64() * 1e3
    );
    let found = |f: &check::Found| format!("{:.1} (worst {:.1}, layer {})", f.all, f.worst, f.layer);
    println!(
        "  mm2: edge {:.0}, bare {}, outside {}, heaped {}, in the air {} | {} retractions, {:.1} m of travel",
        r.edge,
        found(&r.bare),
        found(&r.outside),
        found(&r.heaped),
        found(&r.in_air),
        r.retractions,
        r.travel / 1e3
    );
    let grams = r.plastic.iter().map(|(k, v)| format!("{k} {:.2}", v * plastic.density));
    println!("  g: {}", grams.collect::<Vec<_>>().join(", "));
    if print.by_reel.len() > 1 {
        let each: Vec<_> = print.by_reel.iter().map(|g| format!("{g:.1}")).collect();
        let order = if print.beside { "one colour after another" } else { "layer by layer" };
        println!("  {} g by reel, {} changes, {order}", each.join(" + "), print.changes);
    }
    if let Some(b) = printer.beside {
        check::hits(&print.gcode, b.around, b.under).iter().for_each(|f| println!("  FAULT {f}"));
    }
    r.faults.iter().for_each(|f| println!("  FAULT {f}"));
    for i in looks {
        let Some(s) = sheets.get(i) else { continue };
        std::fs::write(format!("{out}.{i}.svg"), check::picture(s, &shapes[i], how.height))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
