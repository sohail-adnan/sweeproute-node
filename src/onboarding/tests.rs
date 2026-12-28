//! Tests for the merchant signup flow.

use super::{MerchantSignupInput, OnboardingError, SignupFlow, SignupStage};

fn input() -> MerchantSignupInput {
    MerchantSignupInput {
        business_name: "Corner Store".to_string(),
        contact_email: "owner@example.com".to_string(),
        settlement_currency: "USD".to_string(),
    }
}

#[test]
fn a_valid_signup_waits_for_email_verification_then_completes() {
    let mut flow = SignupFlow::start(input()).expect("signup must start");
    assert_eq!(flow.stage(), SignupStage::EmailVerification);
    assert_eq!(flow.input().business_name, "Corner Store");
    flow.mark_email_verified().expect("transition must pass");
    assert_eq!(flow.stage(), SignupStage::Completed);
}

#[test]
fn invalid_input_never_enters_the_flow() {
    let mut bad_email = input();
    bad_email.contact_email = "not-an-email".to_string();
    assert!(matches!(
        SignupFlow::start(bad_email),
        Err(OnboardingError::InvalidInput(_))
    ));
    let mut short_name = input();
    short_name.business_name = "x".to_string();
    assert!(matches!(
        SignupFlow::start(short_name),
        Err(OnboardingError::InvalidInput(_))
    ));
    let mut bad_currency = input();
    bad_currency.settlement_currency = "USDD".to_string();
    assert!(matches!(
        SignupFlow::start(bad_currency),
        Err(OnboardingError::InvalidInput(_))
    ));
}

#[test]
fn final_stages_refuse_every_further_transition() {
    let mut flow = SignupFlow::start(input()).expect("signup must start");
    flow.mark_email_verified().expect("transition must pass");
    assert_eq!(
        flow.mark_email_verified(),
        Err(OnboardingError::InvalidTransition {
            stage: SignupStage::Completed,
            attempted: SignupStage::Completed,
        })
    );
    assert_eq!(
        flow.reject(),
        Err(OnboardingError::InvalidTransition {
            stage: SignupStage::Completed,
            attempted: SignupStage::Rejected,
        })
    );
    assert_eq!(flow.stage(), SignupStage::Completed);
}

#[test]
fn a_rejected_signup_stays_rejected() {
    let mut flow = SignupFlow::start(input()).expect("signup must start");
    flow.reject().expect("rejection must pass");
    assert_eq!(flow.stage(), SignupStage::Rejected);
    assert!(flow.mark_email_verified().is_err());
    assert_eq!(flow.stage(), SignupStage::Rejected);
}
