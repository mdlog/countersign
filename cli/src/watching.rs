//! What a verifier that acts on its own does, and does not, take up.
//!
//! Requests come from strangers. Whatever they ask, they must not be able to
//! make a verifier say something that harms code it has no reason to doubt.

use serde_json::Value;

/// Whether code still has to be checked, given the verifier's own statement
/// about it (null if there is none) and the recipe someone asked to follow, if
/// it was a request.
pub fn is_work(said: &Value, requested: Option<&str>) -> bool {
    if said.is_null() {
        return true;
    }
    // Reproduced once is reproduced: no other recipe can change that.
    if said["outcome"] == "Reproduced" {
        return false;
    }
    requested.is_some_and(|recipe| said["recipe_id"] != recipe)
}

/// Whether a result should go on record. That code was reproduced always
/// should. That it was not is an objection, which stops upgrades, and is only
/// fair if the recipe is the one the code itself `claims`. Anyone can propose
/// a recipe that does not lead to somebody else's code.
pub fn is_fair(reproduced: bool, recipe: &str, claims: Option<&str>) -> bool {
    reproduced || claims == Some(recipe)
}
