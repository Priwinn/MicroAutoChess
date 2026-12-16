use std::rc::Rc;

use microautochess::params::GameParams;

pub fn params() -> Rc<GameParams> {
    Rc::new(GameParams::default())
}
