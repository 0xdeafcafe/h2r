//! Accounting for the directory-backed Havok overflow pools.

#[derive(Clone, Copy)]
pub struct DirectoryEntry(u32);

impl DirectoryEntry {
    /// Directory records grow down from the end of their allocation.
    pub fn record_offset(self) -> u32 {
        self.0.wrapping_mul(8)
    }

    /// The size is the upper word of each record.
    pub fn size_offset_from_end(self) -> u32 {
        self.record_offset().wrapping_add(4)
    }
}

/// A scan can read a fixed directory or a live report that updates its
/// running total in place. The live form samples the count each iteration
/// because the tally and directory can share storage.
pub trait DirectoryScan {
    type Error;

    fn entry_bytes(&mut self, entry: DirectoryEntry) -> Result<u32, Self::Error>;
    fn total(&mut self) -> Result<u32, Self::Error>;
    fn set_total(&mut self, before: u32, bytes: u32, total: u32) -> Result<(), Self::Error>;
    fn count_after(&mut self, completed: u32) -> Result<i32, Self::Error>;
}

pub(crate) fn scan_directory<S: DirectoryScan>(
    scan: &mut S,
    mut count: i32,
) -> Result<(), S::Error> {
    let mut index = 0u32;
    while (index as i32) < count {
        let bytes = scan.entry_bytes(DirectoryEntry(index))?;
        let before = scan.total()?;
        scan.set_total(before, bytes, before.wrapping_add(bytes))?;
        index = index.wrapping_add(1);
        count = scan.count_after(index)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub enum PoolKind {
    Primary,
    Secondary,
}

#[derive(Clone, Copy)]
pub enum Count {
    Initial,
    Scan,
    Final,
}

#[derive(Clone, Copy)]
pub enum Statistic {
    EmptyWord(usize),
    ObjectBytes,
    InitialCount,
    InitialTotal,
    FinalCount,
    TrailingZero,
}

#[derive(Clone, Copy)]
pub enum Reported {
    Present,
    Absent,
}

pub trait Report: DirectoryScan {
    fn read_count(&mut self, sample: Count) -> Result<u32, Self::Error>;
    fn write(&mut self, field: Statistic, value: u32) -> Result<(), Self::Error>;
    fn begin_scan(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn end_scan(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

pub fn report_usage<R: Report>(
    report: &mut R,
    kind: PoolKind,
    present: bool,
) -> Result<Reported, R::Error> {
    if !present {
        let words = match kind {
            PoolKind::Primary => 4,
            PoolKind::Secondary => 5,
        };
        for word in 0..words {
            report.write(Statistic::EmptyWord(word), 0)?;
        }
        return Ok(Reported::Absent);
    }

    report.write(Statistic::ObjectBytes, 48)?;
    let count = report.read_count(Count::Initial)?;
    report.write(Statistic::InitialCount, count)?;
    report.write(Statistic::InitialTotal, 0)?;

    let count = report.read_count(Count::Scan)? as i32;
    if count > 0 {
        report.begin_scan()?;
        scan_directory(report, count)?;
        report.end_scan()?;
    }

    // The primary report samples the count again after writing the tally.
    // The secondary report keeps the first count and leaves its extra word alone.
    if let PoolKind::Primary = kind {
        let count = report.read_count(Count::Final)?;
        report.write(Statistic::FinalCount, count)?;
    }
    report.write(Statistic::TrailingZero, 0)?;
    Ok(Reported::Present)
}
