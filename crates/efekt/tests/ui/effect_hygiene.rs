//! The code that the macros generate does not depend on what the names around it mean.

#![allow(dead_code, non_upper_case_globals, non_camel_case_types)]
#![deny(warnings)]

use efekt::{Environment, effect, service, untracked};

macro_rules! constants {
    ($($name:ident)*) => { $(pub const $name: usize = 5;)* };
}

macro_rules! statics {
    ($($name:ident)*) => { $(pub static $name: usize = 5;)* };
}

macro_rules! unit_structs {
    ($($name:ident)*) => { $(pub struct $name;)* };
}

macro_rules! bodies {
    () => {
        #[effect]
        pub async fn question_mark() -> Result<u32, ()> {
            let n = Ok::<u32, ()>(1)?;
            Ok(n)
        }

        #[effect]
        pub async fn early_return(n: u32) -> Result<u32, ()> {
            if n > 1 {
                return Err(());
            }
            Ok(n)
        }

        #[effect]
        pub async fn nested(_: u32, (a, b): (u32, u32)) -> Result<u32, ()> {
            Ok(question_mark().await? + early_return(a).await? + b)
        }

        #[effect]
        pub async fn unknown_macro(n: u32, _: u32) -> Result<u32, ()> {
            macro_rules! leave {
                ($n:expr) => {
                    return Ok($n)
                };
            }
            if n > 1 {
                leave!(n);
            }
            Ok(early_return(n).await?)
        }

        pub enum Label {}

        #[effect(env = "app")]
        #[requires(Counter)]
        #[effects(Label = between(1, 2))]
        pub async fn graded(n: u32, _: u32) -> Result<u32, ()> {
            let n = match untracked(question_mark().run()).await {
                Ok(n) if n > 1 => return app.counter().count(1, n).await,
                _ => 'block: {
                    if n > 1 && app.counter().count(1, n).await.is_ok() {
                        break 'block 2;
                    }
                    assert!(n > 0, "{n}");
                    n
                }
            };
            Ok(app.counter().count(n, 2).await? + 1)
        }

        #[service(send)]
        pub trait Counter {
            #[emits(Label)]
            async fn count(&self, n: u32, _: u32) -> Result<u32, ()> {
                Ok(Ok::<u32, ()>(n)?)
            }
        }

        pub struct Zero;

        impl Counter for Zero {}

        #[derive(Environment)]
        pub struct App {
            #[provides(Counter)]
            pub zero: Zero,
        }

        pub fn run() {
            let app = App { zero: Zero };
            assert_eq!(pollster::block_on(nested(1, (1, 2)).run_with(&app)), Ok(4));
            assert_eq!(pollster::block_on(unknown_macro(2, 0).run()), Ok(2));
            assert_eq!(pollster::block_on(app.counter().count(1, 2)), Ok(1));
            assert_eq!(pollster::block_on(graded(3, 0).run_with(&app)), Ok(3));
        }
    };
}

mod constants {
    use super::*;

    constants! {
        __operand __parameter0 __parameter1 context cx env environment error f future operand
        operation output plan provided result service shared this value argument0 argument1 grade
        joined operations rest slot0 slot1 state
    }
    bodies!();
}

mod statics {
    use super::*;

    statics! {
        __operand __parameter0 __parameter1 context cx env environment error f future operand
        operation output plan provided result service shared this value argument0 argument1 grade
        joined operations rest slot0 slot1 state
    }
    bodies!();
}

mod unit_structs {
    use super::*;

    unit_structs! {
        __operand __parameter0 __parameter1 context cx env environment error f future operand
        operation output plan provided result service shared this value argument0 argument1 grade
        joined operations rest slot0 slot1 state
    }
    bodies!();
}

mod local {
    use super::*;

    const value: usize = 5;

    #[effect]
    pub async fn example() -> Result<usize, ()> {
        const error: usize = 1;
        const result: usize = 2;
        const environment: usize = 3;
        const __operand: usize = 4;

        let n = Ok::<usize, ()>(1)?;
        Ok(n + value + error + result + environment + __operand)
    }
}

fn main() {
    constants::run();
    statics::run();
    unit_structs::run();
    assert_eq!(pollster::block_on(local::example().run()), Ok(16));
}
