//! Awaits effects in the arguments of every supported macro without causing a warning.

#![deny(warnings, clippy::pedantic)]

extern crate alloc;

use std::fmt::{Error, Write};

use efekt::effect;
use pollster::block_on;

#[effect]
async fn number(value: usize) -> Result<usize, Error> {
    Ok(value)
}

#[effect]
async fn unqualified(text: &mut String) -> Result<usize, Error> {
    assert!(number(1).await? == 1);
    assert!(
        number(1).await? == 1,
        "{} {last}",
        number(2).await?,
        last = number(3).await?,
    );
    debug_assert!(number(1).await? == 1,);
    assert_eq!(number(1).await?, 1);
    assert_ne!(number(1).await?, 2, "{}", number(2).await?);
    debug_assert_eq!(number(1).await?, 1,);
    debug_assert_ne!(number(1).await?, 2);
    print!("{}", number(1).await?);
    println!();
    println!("{0} {0:>1$}", number(1).await?, number(2).await?);
    eprint!("{:?}", number(1).await);
    eprintln!("{}", number(1).await?);
    write!(text, "{}", number(1).await?)?;
    writeln!(text, "{one}", one = number(1).await?)?;
    text.write_fmt(format_args!("{}", number(1).await?))?;
    if matches!(number(1).await, Ok(0) | Err(Error)) {
        panic!("{}", number(1).await?);
    }
    let elements = vec![number(1).await?, number(2).await?];
    let repeated = vec![number(3).await?; number(4).await?];
    let text = format!("{text}{}", number(1).await?);
    Ok(elements.len() + repeated.len() + text.len())
}

#[effect]
async fn qualified(text: &mut String) -> Result<usize, Error> {
    std::assert!(number(1).await? == 1);
    core::assert!(number(1).await? == 1, "{}", number(2).await?);
    ::core::assert!(number(1).await? == 1);
    ::std::debug_assert!(number(1).await? == 1);
    core::assert_eq!(number(1).await?, 1);
    std::println!("{}", number(1).await?);
    core::write!(text, "{}", number(1).await?)?;
    if core::matches!(number(1).await?, one if one == number(2).await?) {
        std::panic!("{}", number(1).await?);
    }
    let elements = std::vec![number(1).await?];
    let more = ::std::vec![number(1).await?; 2];
    let other = alloc::vec![number(1).await?, number(2).await?, number(3).await?];
    Ok(elements.len() + more.len() + other.len())
}

fn main() {
    let mut text = String::new();
    assert_eq!(block_on(unqualified(&mut text).run()), Ok(2 + 4 + 5));
    assert_eq!(text, "11\n1");
    assert_eq!(block_on(qualified(&mut text).run()), Ok(1 + 2 + 3));
}
