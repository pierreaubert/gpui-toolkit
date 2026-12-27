//! Legacy VTK (`.vtk`) ASCII unstructured-grid read and write.
//!
//! This is the interchange subset: points, cells with VTK type codes, and
//! scalar/vector point and cell data (tensor/complex fields are not
//! written). It covers the files most solvers still export for quick
//! inspection; binary and XML (`.vtu`) formats are separate concerns and
//! are not silently approximated here. Validity masks follow the shared
//! IO convention in `validity.rs`: masked entries are written as NaN with
//! a `<name>__valid` companion, and readers restore masks from it.

// Rust guideline compliant 2026-02-21

use gpui_mesh::{Association, CellType, Cells, DataSet, Field, FieldData};
use std::fmt::Write as _;

/// VTK cell type codes for the supported kinds.
fn vtk_code(kind: CellType) -> u32 {
    match kind {
        CellType::Vertex => 1,
        CellType::Line => 3,
        CellType::Triangle => 5,
        CellType::Quad => 9,
        CellType::Tetra => 10,
        CellType::Hexahedron => 12,
        CellType::Wedge => 13,
        CellType::Pyramid => 14,
        CellType::Polygon => 7,
        CellType::Tri6 => 22,
        CellType::Quad8 => 23,
        CellType::Tet10 => 24,
        CellType::Quad9 => 28,
        CellType::Pri18 => 32,
    }
}

fn from_vtk_code(code: u32) -> Option<CellType> {
    Some(match code {
        1 => CellType::Vertex,
        3 => CellType::Line,
        5 => CellType::Triangle,
        9 => CellType::Quad,
        10 => CellType::Tetra,
        12 => CellType::Hexahedron,
        13 => CellType::Wedge,
        14 => CellType::Pyramid,
        7 => CellType::Polygon,
        22 => CellType::Tri6,
        23 => CellType::Quad8,
        24 => CellType::Tet10,
        28 => CellType::Quad9,
        32 => CellType::Pri18,
        _ => return None,
    })
}

/// Serializes a dataset as legacy VTK ASCII `UNSTRUCTURED_GRID` text.
#[must_use]
pub fn write_vtk(dataset: &DataSet) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# vtk DataFile Version 3.0");
    let _ = writeln!(out, "{}", dataset.id);
    let _ = writeln!(out, "ASCII");
    let _ = writeln!(out, "DATASET UNSTRUCTURED_GRID");
    let _ = writeln!(out, "POINTS {} double", dataset.point_count());
    for p in dataset.positions.iter() {
        let _ = writeln!(out, "{} {} {}", p[0], p[1], p[2]);
    }
    let total_connectivity: usize = (0..dataset.cell_count())
        .map(|c| 1 + dataset.cells.cell(c).map_or(0, <[u32]>::len))
        .sum();
    let _ = writeln!(out, "CELLS {} {}", dataset.cell_count(), total_connectivity);
    for cell in 0..dataset.cell_count() {
        let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
        let _ = write!(out, "{}", nodes.len());
        for node in nodes {
            let _ = write!(out, " {node}");
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(out, "CELL_TYPES {}", dataset.cell_count());
    for kind in dataset.cells.types.iter() {
        let _ = writeln!(out, "{}", vtk_code(*kind));
    }
    write_fields(
        &mut out,
        "POINT_DATA",
        dataset.point_count(),
        &dataset.point_data,
    );
    write_fields(
        &mut out,
        "CELL_DATA",
        dataset.cell_count(),
        &dataset.cell_data,
    );
    out
}

fn write_fields(out: &mut String, header: &str, count: usize, fields: &[Field]) {
    let writable: Vec<&Field> = fields
        .iter()
        .filter(|f| matches!(f.data, FieldData::Scalar(_) | FieldData::Vector(_)))
        .collect();
    if writable.is_empty() {
        return;
    }
    let _ = writeln!(out, "{header} {count}");
    for field in writable {
        // Masked entries are exported as NaN plus a `<name>__valid`
        // companion (see validity.rs), never as placeholder measurements.
        let flat = crate::validity::canonical_flat(field);
        match &field.data {
            FieldData::Scalar(_) => {
                let _ = writeln!(out, "SCALARS {} double 1", field.name);
                let _ = writeln!(out, "LOOKUP_TABLE default");
                for value in &flat {
                    let _ = writeln!(out, "{value}");
                }
            }
            FieldData::Vector(_) => {
                let _ = writeln!(out, "VECTORS {} double", field.name);
                for value in flat.as_chunks::<3>().0 {
                    let _ = writeln!(out, "{} {} {}", value[0], value[1], value[2]);
                }
            }
            _ => {}
        }
        if let Some(mask) = crate::validity::active_mask(field) {
            let _ = writeln!(
                out,
                "SCALARS {} double 1",
                crate::validity::mask_name(&field.name)
            );
            let _ = writeln!(out, "LOOKUP_TABLE default");
            for valid in mask {
                let _ = writeln!(out, "{}", if *valid { 1.0 } else { 0.0 });
            }
        }
    }
}

/// Parses legacy VTK ASCII `UNSTRUCTURED_GRID` text.
///
/// # Errors
///
/// Returns a description of the first structural problem encountered.
pub fn read_vtk(text: &str) -> Result<DataSet, String> {
    let mut rest = text;
    let header = next_nonempty_line(&mut rest).ok_or("empty file")?;
    if !header.starts_with("# vtk DataFile") {
        return Err(format!("missing VTK header, found '{header}'"));
    }
    let title = next_nonempty_line(&mut rest)
        .unwrap_or("dataset")
        .to_string();
    let mut cursor = TokenCursor {
        rest,
        line: "",
        peeked: None,
    };
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut cells = Cells::from_cells(&[]);
    let mut point_data: Vec<Field> = Vec::new();
    let mut cell_data: Vec<Field> = Vec::new();
    while let Some(keyword) = cursor.next() {
        match keyword {
            "POINTS" => {
                let count: usize = cursor.parse()?;
                cursor.next(); // dtype
                cursor.require_tokens(count, 3, "POINTS")?;
                positions.reserve(count);
                for _ in 0..count {
                    positions.push([cursor.parse()?, cursor.parse()?, cursor.parse()?]);
                }
            }
            "CELLS" => {
                let count: usize = cursor.parse()?;
                let total: usize = cursor.parse()?;
                // `total` counts every connectivity token incl. the
                // per-cell sizes, so it bounds the whole block.
                cursor.require_tokens(total, 1, "CELLS")?;
                if count > total {
                    return Err(format!(
                        "CELLS declares {count} entries but only {total} connectivity tokens"
                    ));
                }
                let mut offsets = Vec::with_capacity(count + 1);
                offsets.push(0u64);
                let mut connectivity = Vec::with_capacity(total - count);
                for _ in 0..count {
                    let n: usize = cursor.parse()?;
                    cursor.require_tokens(n, 1, "CELLS entry")?;
                    for _ in 0..n {
                        connectivity.push(cursor.parse()?);
                    }
                    offsets.push(connectivity.len() as u64);
                }
                // Types are patched in when CELL_TYPES is parsed below.
                cells = Cells {
                    types: vec![CellType::Triangle; count].into(),
                    offsets: offsets.into(),
                    connectivity: connectivity.into(),
                };
            }
            "CELL_TYPES" => {
                let count: usize = cursor.parse()?;
                cursor.require_tokens(count, 1, "CELL_TYPES")?;
                let mut types = Vec::with_capacity(count);
                for _ in 0..count {
                    let code: u32 = cursor.parse()?;
                    types.push(
                        from_vtk_code(code)
                            .ok_or_else(|| format!("unsupported VTK cell type {code}"))?,
                    );
                }
                cells.types = types.into();
            }
            "POINT_DATA" | "CELL_DATA" => {
                let is_point = keyword == "POINT_DATA";
                let expected_count: usize = cursor.parse()?;
                let target = if is_point {
                    &mut point_data
                } else {
                    &mut cell_data
                };
                parse_attributes(&mut cursor, target, is_point, expected_count)?;
            }
            other => {
                return Err(format!("unsupported VTK keyword '{other}'"));
            }
        }
    }
    crate::validity::restore_masks(&mut point_data);
    crate::validity::restore_masks(&mut cell_data);
    let mut dataset = DataSet::new(title, positions, cells);
    dataset.point_data = point_data;
    dataset.cell_data = cell_data;
    dataset
        .validate()
        .map_err(|e| format!("parsed dataset is invalid: {e}"))?;
    Ok(dataset)
}

fn next_nonempty_line<'a>(rest: &mut &'a str) -> Option<&'a str> {
    while !rest.is_empty() {
        let line = if let Some((head, tail)) = rest.split_once('\n') {
            *rest = tail;
            head
        } else {
            let head = *rest;
            *rest = "";
            head
        };
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    None
}

fn parse_attributes(
    cursor: &mut TokenCursor<'_>,
    target: &mut Vec<Field>,
    is_point: bool,
    expected_count: usize,
) -> Result<(), String> {
    // Attribute blocks run until the next top-level keyword, which the
    // token stream cannot delimit; scalar/vector blocks have known
    // lengths only from the dataset, so parse greedily by declared counts
    // recorded in the field headers themselves. The caller guarantees the
    // file orders POINT_DATA/CELL_DATA last, as writers emit them.
    while let Some(keyword) = cursor.peek() {
        match keyword {
            "SCALARS" => {
                cursor.next();
                let name = cursor.next().ok_or("SCALARS without a name")?.to_string();
                cursor.next(); // dtype
                if cursor.peek().is_some_and(|t| t.parse::<usize>().is_ok()) {
                    let _components: usize = cursor.parse().unwrap_or(1);
                }
                if cursor.peek() == Some("LOOKUP_TABLE") {
                    cursor.next();
                    cursor.next();
                }
                // Bound initial capacity by what the remaining text can hold.
                let cap = expected_count.min(cursor.max_remaining_tokens());
                let mut values = Vec::with_capacity(cap);
                while let Some(token) = cursor.peek() {
                    if is_keyword(token) {
                        break;
                    }
                    values.push(cursor.parse::<f64>()?);
                }
                let mut field = Field::scalar(name, values);
                if !is_point {
                    field = field.on_cells();
                }
                target.push(field);
            }
            "VECTORS" => {
                cursor.next();
                let name = cursor.next().ok_or("VECTORS without a name")?.to_string();
                cursor.next(); // dtype
                let cap = expected_count.min(cursor.max_remaining_tokens() / 3);
                let mut values = Vec::with_capacity(cap);
                while let Some(token) = cursor.peek() {
                    if is_keyword(token) {
                        break;
                    }
                    values.push([
                        cursor.parse::<f64>()?,
                        cursor.parse::<f64>()?,
                        cursor.parse::<f64>()?,
                    ]);
                }
                let mut field = Field::vector(name, values);
                if !is_point {
                    field.association = Association::Cell;
                }
                target.push(field);
            }
            _ => break,
        }
    }
    Ok(())
}

fn is_keyword(token: &str) -> bool {
    matches!(
        token,
        "POINTS"
            | "CELLS"
            | "CELL_TYPES"
            | "POINT_DATA"
            | "CELL_DATA"
            | "SCALARS"
            | "VECTORS"
            | "LOOKUP_TABLE"
    )
}

#[derive(Clone)]
struct TokenCursor<'a> {
    rest: &'a str,
    line: &'a str,
    peeked: Option<&'a str>,
}

impl<'a> TokenCursor<'a> {
    /// Conservative upper bound on remaining whitespace-separated tokens,
    /// computable in O(1) without scanning or allocating.
    fn max_remaining_tokens(&self) -> usize {
        usize::from(self.peeked.is_some())
            + self.line.len().div_ceil(2)
            + self.rest.len().div_ceil(2)
    }

    fn count_remaining_tokens(&self) -> usize {
        let mut clone = self.clone();
        let mut count = 0usize;
        while clone.next().is_some() {
            count += 1;
        }
        count
    }

    /// Fails unless the remaining text can hold at least `count * per_item`
    /// tokens, so header-declared counts are validated against the actual
    /// input before any `with_capacity` trusts them (a truncated or hostile
    /// header otherwise aborts on a giant allocation).
    fn require_tokens(&self, count: usize, per_item: usize, what: &str) -> Result<(), String> {
        let needed = count
            .checked_mul(per_item)
            .ok_or_else(|| format!("{what} count {count} overflows"))?;
        if needed > self.max_remaining_tokens() {
            let remaining = self.count_remaining_tokens();
            return Err(format!(
                "{what} declares {count} entries ({needed} tokens) but only {remaining} tokens remain"
            ));
        }
        Ok(())
    }

    fn next_raw(&mut self) -> Option<&'a str> {
        loop {
            self.line = self.line.trim_start();
            if !self.line.is_empty() {
                let end = self
                    .line
                    .find(char::is_whitespace)
                    .unwrap_or(self.line.len());
                let token = &self.line[..end];
                self.line = &self.line[end..];
                return Some(token);
            }
            let next_line = next_nonempty_line(&mut self.rest)?;
            if next_line == "ASCII" || next_line.starts_with("DATASET") {
                continue;
            }
            self.line = next_line;
        }
    }

    fn next(&mut self) -> Option<&'a str> {
        if let Some(token) = self.peeked.take() {
            return Some(token);
        }
        self.next_raw()
    }

    fn peek(&mut self) -> Option<&'a str> {
        if self.peeked.is_none() {
            self.peeked = self.next_raw();
        }
        self.peeked
    }

    fn parse<T: std::str::FromStr>(&mut self) -> Result<T, String> {
        let token = self
            .next()
            .ok_or_else(|| "unexpected end of file".to_string())?;
        token
            .parse::<T>()
            .map_err(|_| format!("expected a number, found '{token}'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_an_unstructured_dataset() {
        let dataset = DataSet::structured_grid("room", [2, 2, 2], [0.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("pressure", vec![0.5; 8]).labelled("Pressure", "Pa"))
            .with_field(Field::vector("velocity", vec![[1.0, 0.0, 0.0]; 8]));
        let text = write_vtk(&dataset);
        let parsed = read_vtk(&text).unwrap();
        assert_eq!(parsed.point_count(), 8);
        assert_eq!(parsed.cell_count(), 1);
        assert_eq!(parsed.cells.types[0], CellType::Hexahedron);
        assert_eq!(
            parsed
                .field(Association::Point, "pressure")
                .unwrap()
                .as_scalar()
                .unwrap(),
            &[0.5; 8]
        );
        assert_eq!(parsed.validate(), Ok(()));
    }

    #[test]
    fn rejects_a_non_vtk_file() {
        read_vtk("hello\nworld").unwrap_err();
    }

    #[test]
    fn rejects_counts_beyond_available_tokens() {
        // Hostile headers must fail the token-budget check, not abort
        // on a capacity allocation sized by the declared count.
        let header = "# vtk DataFile Version 3.0\nt\nASCII\nDATASET UNSTRUCTURED_GRID\n";
        for hostile in [
            format!("{header}POINTS 1000000000 double\n0 0 0\n"),
            format!("{header}POINTS 1 double\n0 0 0\nCELLS 1000000000 4000000000\n3 0 0 0\n"),
            format!("{header}POINTS 1 double\n0 0 0\nCELLS 1 1000000001\n1000000000 0\n"),
            format!("{header}POINTS 1 double\n0 0 0\nCELL_TYPES 1000000000\n5\n"),
        ] {
            let error = read_vtk(&hostile).unwrap_err();
            assert!(error.contains("tokens remain"), "{error}");
        }
    }

    #[test]
    fn streaming_parser_handles_crlf_tabs_and_cell_data() {
        let vtk = "# vtk DataFile Version 3.0\r\n\
            mixed_ws\r\n\
            ASCII\r\n\
            DATASET UNSTRUCTURED_GRID\r\n\
            POINTS\t4\tdouble\r\n\
            0 0 0\t1 0 0\r\n\
            0 1 0  0 0 1\r\n\
            CELLS 1 5\r\n\
            4\t0 1 2 3\r\n\
            CELL_TYPES 1\r\n\
            10\r\n\
            POINT_DATA 4\r\n\
            SCALARS p double\r\n\
            LOOKUP_TABLE default\r\n\
            1.0 2.0\t3.0 4.0\r\n\
            CELL_DATA 1\r\n\
            SCALARS c double 1\r\n\
            LOOKUP_TABLE default\r\n\
            42.0\r\n";
        let ds = read_vtk(vtk).unwrap();
        assert_eq!(ds.point_count(), 4);
        assert_eq!(ds.cell_count(), 1);
        assert_eq!(ds.cells.types[0], CellType::Tetra);
        assert_eq!(
            ds.field(Association::Point, "p")
                .unwrap()
                .as_scalar()
                .unwrap(),
            &[1.0, 2.0, 3.0, 4.0]
        );
        assert_eq!(
            ds.field(Association::Cell, "c")
                .unwrap()
                .as_scalar()
                .unwrap(),
            &[42.0]
        );
        assert_eq!(ds.validate(), Ok(()));
    }
}
