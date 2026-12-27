//! Memory statistics for the size-class runtime pool.

/// Pool inputs read by the statistics query. The two copied counters follow
/// the page-carve count in the pool and pass through unchanged.
#[derive(Clone, Copy)]
pub enum Counter {
    FirstCopied,
    SecondCopied,
    ClassAllocations(u32),
    ClassBytes(u32),
    PageBytes,
    PageOverhead,
    CarvedPages,
}

#[derive(Clone, Copy)]
pub enum Statistic {
    FirstCopied,
    SecondCopied,
    ReservedBytes,
    AllocatedBytes,
}

#[derive(Clone, Copy)]
pub enum Product {
    Class(u32),
    Pages,
}

#[derive(Clone, Copy)]
pub enum Sum {
    ClassGroup,
    PreviousGroups,
    PageStride,
}

/// Ordered access keeps the query correct when its destination overlaps the
/// pool. The arithmetic observations let a caller observe intermediate results
/// without computing the statistics a second time.
pub trait Statistics {
    type Error;

    fn read(&mut self, counter: Counter) -> Result<u32, Self::Error>;
    fn write(&mut self, statistic: Statistic, value: u32) -> Result<(), Self::Error>;
    fn product(&mut self, _: Product, _: u32, _: u32, _: u32) {}
    fn sum(&mut self, _: Sum, _: u32, _: u32, _: u32) {}
    fn class_group_complete(&mut self, _: u32) {}
}

pub fn synopsis<S: Statistics>(stats: &mut S) -> Result<(), S::Error> {
    let first = stats.read(Counter::FirstCopied)?;
    stats.write(Statistic::FirstCopied, first)?;
    let second = stats.read(Counter::SecondCopied)?;
    stats.write(Statistic::SecondCopied, second)?;

    let mut allocated = 0u32;
    for first_class in (1..crate::layout::CLASSES).step_by(4) {
        let first = class_bytes(stats, first_class)?;
        let second = class_bytes(stats, first_class + 1)?;
        let pair = first.wrapping_add(second);
        stats.sum(Sum::ClassGroup, first, second, pair);

        let third = class_bytes(stats, first_class + 2)?;
        let partial = pair.wrapping_add(third);
        stats.sum(Sum::ClassGroup, pair, third, partial);

        let fourth = class_bytes(stats, first_class + 3)?;
        let carried = fourth.wrapping_add(allocated);
        stats.sum(Sum::PreviousGroups, fourth, allocated, carried);

        allocated = partial.wrapping_add(carried);
        stats.class_group_complete(allocated);
    }

    let page_bytes = stats.read(Counter::PageBytes)?;
    let overhead = stats.read(Counter::PageOverhead)?;
    let stride = overhead.wrapping_add(page_bytes);
    stats.sum(Sum::PageStride, overhead, page_bytes, stride);
    let carved_pages = stats.read(Counter::CarvedPages)?;
    let reserved = stride.wrapping_mul(carved_pages);
    stats.product(Product::Pages, stride, carved_pages, reserved);
    stats.write(Statistic::ReservedBytes, reserved)?;
    stats.write(Statistic::AllocatedBytes, allocated)
}

fn class_bytes<S: Statistics>(stats: &mut S, class: u32) -> Result<u32, S::Error> {
    let count = stats.read(Counter::ClassAllocations(class))?;
    let size = stats.read(Counter::ClassBytes(class))?;
    let bytes = count.wrapping_mul(size);
    stats.product(Product::Class(class), count, size, bytes);
    Ok(bytes)
}
