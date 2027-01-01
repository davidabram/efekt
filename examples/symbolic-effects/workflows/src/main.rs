//! Runs the workflows with slices of different lengths, and prints what they do.

use pollster::block_on;
use records::{Error, Order, load_users};
use workflows::counter::Counter;
use workflows::{Env, load_groups, pay, refresh_orders, remind};

fn main() -> Result<(), Error> {
    println!("items | users loaded, orders loaded, orders saved, messages");
    for length in 0..4 {
        let env = Env::<Counter>::default();
        let ids: Vec<_> = (0..length).collect();
        let orders: Vec<_> = ids.iter().map(|&id| Order { id, is_paid: false }).collect();

        let users = block_on(load_users(&ids).run_with(&env))?;
        block_on(load_groups(&ids, &[7]).run_with(&env))?;
        block_on(refresh_orders(&orders, &ids).run_with(&env))?;
        block_on(pay(1, &ids).run_with(&env))?;
        block_on(remind(&users).run_with(&env))?;
        println!("{length:5} | {:?}", env.services.counts());
    }
    Ok(())
}
