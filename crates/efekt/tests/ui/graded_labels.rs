//! Names of labels that look different or the same, although the compiler sees it the other way round.
//!
//! Each function reads nothing if `skip` is true.

use efekt::{effect, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn leaves_a_raw_label(skip: bool) -> Result<u32, ()> {
    'r#end: {
        if skip {
            break 'end;
        }
        env.database().read().await?;
    }
    Ok(0)
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn leaves_a_label_with_a_raw_name(skip: bool) -> Result<u32, ()> {
    let value = 'end: {
        if skip {
            break 'r#end 1;
        }
        env.database().read().await?
    };
    Ok(value)
}

macro_rules! leaves_the_outer_block {
    ($outer:lifetime) => {
        #[effect]
        #[requires(Database)]
        #[effects(Read = exactly(1))]
        async fn leaves_the_label_of_the_caller(skip: bool) -> Result<u32, ()> {
            $outer: {
                'end: {
                    if skip {
                        break $outer;
                    }
                    break 'end;
                }
                env.database().read().await?;
            }
            Ok(0)
        }

        #[effect]
        #[requires(Database)]
        #[effects(Read = exactly(1))]
        async fn leaves_the_label_of_the_macro(skip: bool) -> Result<u32, ()> {
            'end: {
                $outer: {
                    if skip {
                        break 'end;
                    }
                    break $outer;
                }
                env.database().read().await?;
            }
            Ok(0)
        }
    };
}

leaves_the_outer_block!('end);

fn main() {}
