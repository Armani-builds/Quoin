//! Minimal prerequisite registry for academy courses.
//!
//! A course may require that one or more other courses have been completed
//! before a learner can enrol. The registry only stores that mapping; callers
//! decide what "completed" means for their course.

use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Symbol, Vec};

const ADMIN: Symbol = symbol_short!("admin");
const CAPACITY: Symbol = symbol_short!("capacity");
const ENROLLED: Symbol = symbol_short!("enrolled");
const ENROLLMENT: Symbol = symbol_short!("enroll");

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoursePrerequisites {
    pub course_id: Symbol,
    pub required: Vec<Symbol>,
}

#[contract]
pub struct AcademyPrerequisitesContract;

#[contractimpl]
impl AcademyPrerequisitesContract {
    /// Set the admin allowed to write prerequisite rules.
    pub fn initialize(env: Env, admin: Address) {
        env.storage().instance().set(&ADMIN, &admin);
    }

    /// Record the courses that must be completed before `course_id`.
    pub fn set_prerequisites(env: Env, admin: Address, course_id: Symbol, required: Vec<Symbol>) {
        require_admin(&env, &admin);

        env.storage()
            .persistent()
            .set(&(symbol_short!("prereq"), course_id), &required);
    }

    /// Set the maximum number of learners that may enrol in a course.
    pub fn set_course_capacity(
        env: Env,
        admin: Address,
        course_id: Symbol,
        capacity: u32,
    ) {
        require_admin(&env, &admin);

        let enrolled: u32 = env
            .storage()
            .persistent()
            .get(&(ENROLLED, course_id.clone()))
            .unwrap_or(0);
        if capacity < enrolled {
            panic!("capacity below current enrollment");
        }

        env.storage()
            .persistent()
            .set(&(CAPACITY, course_id), &capacity);
    }

    /// Enrol a learner only after validating prerequisites and available seats.
    ///
    /// Courses without an explicitly configured capacity are unlimited. The
    /// completed-course list is supplied by the caller, as in
    /// `meets_prerequisites`.
    pub fn enroll(
        env: Env,
        learner: Address,
        course_id: Symbol,
        completed: Vec<Symbol>,
    ) {
        learner.require_auth();

        if !Self::meets_prerequisites(env.clone(), course_id.clone(), completed) {
            panic!("prerequisites not met");
        }

        let enrollment_key = (ENROLLMENT, course_id.clone(), learner);
        if env.storage().persistent().has(&enrollment_key) {
            panic!("already enrolled");
        }

        let enrolled_key = (ENROLLED, course_id.clone());
        let enrolled: u32 = env.storage().persistent().get(&enrolled_key).unwrap_or(0);
        let capacity: u32 = env
            .storage()
            .persistent()
            .get(&(CAPACITY, course_id))
            .unwrap_or(u32::MAX);
        if enrolled >= capacity {
            panic!("course is full");
        }

        env.storage().persistent().set(&enrollment_key, &true);
        env.storage()
            .persistent()
            .set(&enrolled_key, &(enrolled + 1));
    }

    /// Return the number of learners enrolled in a course.
    pub fn enrollment_count(env: Env, course_id: Symbol) -> u32 {
        env.storage()
            .persistent()
            .get(&(ENROLLED, course_id))
            .unwrap_or(0)
    }

    /// Whether `learner` is enrolled in `course_id`.
    pub fn is_enrolled(env: Env, learner: Address, course_id: Symbol) -> bool {
        env.storage()
            .persistent()
            .has(&(ENROLLMENT, course_id, learner))
    }

    /// Return the prerequisites recorded for a course.
    pub fn get_prerequisites(env: Env, course_id: Symbol) -> CoursePrerequisites {
        let required: Vec<Symbol> = env
            .storage()
            .persistent()
            .get(&(symbol_short!("prereq"), course_id.clone()))
            .unwrap_or(Vec::new(&env));

        CoursePrerequisites { course_id, required }
    }

    /// Whether `completed` satisfies every prerequisite of `course_id`.
    pub fn meets_prerequisites(env: Env, course_id: Symbol, completed: Vec<Symbol>) -> bool {
        let required: Vec<Symbol> = env
            .storage()
            .persistent()
            .get(&(symbol_short!("prereq"), course_id))
            .unwrap_or(Vec::new(&env));

        for prerequisite in required.iter() {
            if !completed.iter().any(|done| done == prerequisite) {
                return false;
            }
        }
        true
    }
}

fn require_admin(env: &Env, admin: &Address) {
    admin.require_auth();

    let stored: Address = env
        .storage()
        .instance()
        .get(&ADMIN)
        .unwrap_or_else(|| panic!("not initialized"));
    if admin != &stored {
        panic!("unauthorized");
    }
}
