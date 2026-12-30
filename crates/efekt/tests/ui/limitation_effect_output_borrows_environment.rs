use efekt::{Environment, effect, service};

#[service]
trait Label {
    fn label(&self) -> &str;
}

impl Label for String {
    fn label(&self) -> &str {
        self
    }
}

#[derive(Environment)]
struct App {
    #[provides(Label)]
    label: String,
}

#[effect]
#[requires(Label)]
async fn label<'a>() -> Result<&'a str, ()> {
    Ok(env.label().label())
}

fn main() {
    let app = App {
        label: String::new(),
    };
    let _ = pollster::block_on(label().run_with(&app));
}
