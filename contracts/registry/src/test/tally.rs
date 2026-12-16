use countersign_interface::{Error, Outcome, Tally, MAX_VERIFIERS};
use proptest::prelude::*;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::{vec, Address, BytesN, Env, Vec};
use std::vec::Vec as StdVec;

use super::{hash, recipe, Fixture};

const WASM: u8 = 0xaa;

/// A registry with some verifiers and recipes, and short ways to make
/// statements about one wasm.
struct Scene {
    f: Fixture,
    verifiers: StdVec<Address>,
    recipes: StdVec<BytesN<32>>,
}

impl Scene {
    fn new(verifiers: usize, recipes: u8) -> Self {
        let f = Fixture::new();
        f.env.mock_all_auths();
        let verifiers = (0..verifiers).map(|_| Address::generate(&f.env)).collect();
        let recipes = (0..recipes)
            .map(|i| f.client().propose(&recipe(&f.env, i)))
            .collect();
        Scene {
            f,
            verifiers,
            recipes,
        }
    }

    fn env(&self) -> &Env {
        &self.f.env
    }

    fn reproduced(&self, verifier: usize, recipe: usize) {
        self.f.client().attest(
            &self.verifiers[verifier],
            &hash(self.env(), WASM),
            &self.recipes[recipe],
            &Outcome::Reproduced,
        );
    }

    fn mismatch(&self, verifier: usize, recipe: usize) {
        self.f.client().attest(
            &self.verifiers[verifier],
            &hash(self.env(), WASM),
            &self.recipes[recipe],
            &Outcome::Mismatch(hash(self.env(), 0xbb)),
        );
    }

    fn named(&self, indexes: &[usize]) -> Vec<Address> {
        let mut named = vec![self.env()];
        for &i in indexes {
            named.push_back(self.verifiers[i].clone());
        }
        named
    }

    fn tally(&self, indexes: &[usize]) -> Tally {
        self.f
            .client()
            .tally(&hash(self.env(), WASM), &self.named(indexes))
    }

    fn tally_error(&self, named: &Vec<Address>) -> Error {
        self.f
            .client()
            .try_tally(&hash(self.env(), WASM), named)
            .unwrap_err()
            .unwrap()
    }

    /// Recipe indexes ordered by id, smallest first.
    fn recipes_by_id(&self) -> StdVec<usize> {
        let mut order: StdVec<usize> = (0..self.recipes.len()).collect();
        order.sort_by_key(|&i| self.recipes[i].to_array());
        order
    }
}

fn counts(recipe: Option<&BytesN<32>>, confirmations: u32, objections: u32, silent: u32) -> Tally {
    Tally {
        recipe_id: recipe.cloned(),
        confirmations,
        objections,
        silent,
    }
}

// ------------------------------------------------------------ who is named

#[test]
fn a_tally_must_name_someone() {
    let s = Scene::new(1, 1);
    assert_eq!(s.tally_error(&s.named(&[])), Error::NoVerifiers);
}

#[test]
fn a_tally_may_name_up_to_the_limit_and_no_more() {
    let s = Scene::new(MAX_VERIFIERS as usize + 1, 1);
    let everyone: StdVec<usize> = (0..=MAX_VERIFIERS as usize).collect();

    assert_eq!(
        s.tally(&everyone[..MAX_VERIFIERS as usize]).silent,
        MAX_VERIFIERS
    );
    assert_eq!(s.tally_error(&s.named(&everyone)), Error::TooManyVerifiers);
}

#[test]
fn a_tally_may_not_name_a_verifier_twice() {
    let s = Scene::new(2, 1);
    s.reproduced(0, 0);
    assert_eq!(
        s.tally_error(&s.named(&[0, 1, 0])),
        Error::DuplicateVerifier
    );
}

// --------------------------------------------------------------- counting

#[test]
fn with_no_statements_everyone_named_is_silent() {
    let s = Scene::new(3, 1);
    assert_eq!(s.tally(&[0, 1, 2]), counts(None, 0, 0, 3));
}

#[test]
fn named_verifiers_that_reproduced_the_wasm_are_confirmations() {
    let s = Scene::new(3, 1);
    s.reproduced(0, 0);
    s.reproduced(1, 0);

    assert_eq!(s.tally(&[0, 1, 2]), counts(Some(&s.recipes[0]), 2, 0, 1));
}

#[test]
fn statements_by_verifiers_that_are_not_named_do_not_count() {
    let s = Scene::new(3, 1);
    s.reproduced(0, 0);
    s.reproduced(1, 0);
    s.reproduced(2, 0);

    assert_eq!(s.tally(&[0]), counts(Some(&s.recipes[0]), 1, 0, 0));
}

#[test]
fn a_named_verifier_that_got_a_different_wasm_from_the_same_recipe_is_an_objection() {
    let s = Scene::new(3, 1);
    s.reproduced(0, 0);
    s.reproduced(1, 0);
    s.mismatch(2, 0);

    assert_eq!(s.tally(&[0, 1, 2]), counts(Some(&s.recipes[0]), 2, 1, 0));
}

#[test]
fn a_mismatch_on_some_other_recipe_is_silence_about_this_one() {
    let s = Scene::new(2, 2);
    s.reproduced(0, 0);
    s.mismatch(1, 1);

    assert_eq!(s.tally(&[0, 1]), counts(Some(&s.recipes[0]), 1, 0, 1));
}

/// Verifiers that rebuilt the wasm and all got something else have not been
/// silent. This is the case a reader most needs to see.
#[test]
fn when_nobody_reproduced_the_wasm_the_objections_are_still_reported() {
    let s = Scene::new(3, 1);
    s.mismatch(0, 0);
    s.mismatch(1, 0);

    assert_eq!(s.tally(&[0, 1, 2]), counts(Some(&s.recipes[0]), 0, 2, 1));
}

#[test]
fn a_recipe_someone_reproduced_is_reported_ahead_of_one_that_only_drew_objections() {
    let s = Scene::new(3, 2);
    let [first, second] = [s.recipes_by_id()[0], s.recipes_by_id()[1]];
    s.mismatch(0, first);
    s.reproduced(1, second);
    s.mismatch(2, second);

    assert_eq!(
        s.tally(&[0, 1, 2]),
        counts(Some(&s.recipes[second]), 1, 1, 1)
    );
}

#[test]
fn statements_about_another_wasm_do_not_count() {
    let s = Scene::new(1, 1);
    s.f.client().attest(
        &s.verifiers[0],
        &hash(s.env(), 0xab),
        &s.recipes[0],
        &Outcome::Reproduced,
    );

    assert_eq!(s.tally(&[0]), counts(None, 0, 0, 1));
}

#[test]
fn a_retracted_statement_no_longer_counts() {
    let s = Scene::new(2, 1);
    s.reproduced(0, 0);
    s.reproduced(1, 0);
    s.f.client().retract(&s.verifiers[1], &hash(s.env(), WASM));

    assert_eq!(s.tally(&[0, 1]), counts(Some(&s.recipes[0]), 1, 0, 1));
}

// ------------------------------------------------- choosing between recipes

#[test]
fn among_unopposed_recipes_the_one_with_more_confirmations_is_reported() {
    let s = Scene::new(3, 2);
    s.reproduced(0, 0);
    s.reproduced(1, 1);
    s.reproduced(2, 1);

    assert_eq!(s.tally(&[0, 1, 2]), counts(Some(&s.recipes[1]), 2, 0, 1));
}

#[test]
fn an_unopposed_recipe_is_reported_ahead_of_an_opposed_one_with_more_confirmations() {
    let s = Scene::new(4, 2);
    s.reproduced(0, 0);
    s.reproduced(1, 0);
    s.mismatch(2, 0);
    s.reproduced(3, 1);

    assert_eq!(s.tally(&[0, 1, 2, 3]), counts(Some(&s.recipes[1]), 1, 0, 3));
}

#[test]
fn when_every_recipe_is_opposed_the_one_with_more_confirmations_is_reported() {
    let s = Scene::new(5, 2);
    s.reproduced(0, 0);
    s.reproduced(1, 0);
    s.mismatch(2, 0);
    s.reproduced(3, 1);
    s.mismatch(4, 1);

    assert_eq!(
        s.tally(&[0, 1, 2, 3, 4]),
        counts(Some(&s.recipes[0]), 2, 1, 2)
    );
}

#[test]
fn equally_good_recipes_are_settled_by_the_smaller_id() {
    let s = Scene::new(2, 2);
    let order = s.recipes_by_id();
    // Give the larger id the earlier position in the list, so that position
    // cannot be what decides.
    s.reproduced(0, order[1]);
    s.reproduced(1, order[0]);

    assert_eq!(
        s.tally(&[0, 1]),
        counts(Some(&s.recipes[order[0]]), 1, 0, 1)
    );
}

// ---------------------------------------------------------------- property

/// What each of the verifiers in a pool said: nothing, or a recipe and
/// whether the build reproduced the wasm.
type Said = Option<(usize, bool)>;

const RECIPES: usize = 3;
const POOL: usize = MAX_VERIFIERS as usize;

/// The tally worked out the slow, obvious way.
fn expected(s: &Scene, said: &[Said], named: &[usize]) -> Tally {
    struct Candidate {
        recipe: usize,
        confirmations: u32,
        objections: u32,
    }
    let count = |recipe: usize, reproduced: bool| {
        named
            .iter()
            .filter(|&&verifier| said[verifier] == Some((recipe, reproduced)))
            .count() as u32
    };
    let best = (0..RECIPES)
        .map(|recipe| Candidate {
            recipe,
            confirmations: count(recipe, true),
            objections: count(recipe, false),
        })
        .filter(|candidate| candidate.confirmations + candidate.objections > 0)
        .max_by_key(|candidate| {
            (
                candidate.objections == 0,
                candidate.confirmations,
                core::cmp::Reverse(s.recipes[candidate.recipe].to_array()),
            )
        });
    let total = named.len() as u32;
    match best {
        None => counts(None, 0, 0, total),
        Some(c) => counts(
            Some(&s.recipes[c.recipe]),
            c.confirmations,
            c.objections,
            total - c.confirmations - c.objections,
        ),
    }
}

fn scenario() -> impl Strategy<Value = (StdVec<Said>, StdVec<usize>, StdVec<usize>)> {
    let said = proptest::collection::vec(
        proptest::option::weighted(0.7, (0..RECIPES, proptest::bool::weighted(0.8))),
        POOL,
    );
    let named =
        proptest::sample::subsequence((0..POOL).collect::<StdVec<_>>(), 1..=POOL).prop_shuffle();
    (said, named).prop_flat_map(|(said, named)| {
        let reordered = Just(named.clone()).prop_shuffle();
        (Just(said), Just(named), reordered)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn the_tally_is_what_counting_by_hand_gives_whatever_the_order((said, named, reordered) in scenario()) {
        let s = Scene::new(POOL, RECIPES as u8);
        for (verifier, said) in said.iter().enumerate() {
            match said {
                Some((recipe, true)) => s.reproduced(verifier, *recipe),
                Some((recipe, false)) => s.mismatch(verifier, *recipe),
                None => {}
            }
        }

        let tally = s.tally(&named);

        prop_assert_eq!(&tally, &expected(&s, &said, &named));
        prop_assert_eq!(tally.confirmations + tally.objections + tally.silent, named.len() as u32);
        prop_assert_eq!(&s.tally(&reordered), &tally);
    }
}
