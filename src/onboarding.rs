//! Merchant signup flow (feature `onboarding`, off by default:
//! no signup types, no `garde` dependency from this feature and
//! no behaviour change in a default or minimal build).
//!
//! Scope of this packet is the signup flow only: the input a new
//! merchant submits, and the stage machine the signup moves
//! through — details, email verification, completed, or rejected.
//! There is no database write, no verification email, no session
//! and no API route here; those belong to the sessions, email and
//! merchant-api packets. A flow value is the in-memory record a
//! caller would persist once those land.
//!
//! Library: `garde =0.23.0` (MIT OR Apache-2.0), the same
//! validation library as the `validation` feature — one library
//! for field rules across the node, no second validator. Field
//! rules are garde derive rules only; this module adds no
//! hand-rolled field checks. The stage machine is thin domain
//! glue: transitions are named, one-way, and fail closed.
//!
//! Fail-closed contract: a signup whose input fails garde
//! validation never enters the flow, and a transition that does
//! not match the current stage is refused with
//! [`OnboardingError`]; the stage never changes on an error.

use std::fmt;

use garde::Validate;

/// The details a new merchant submits to sign up, validated by
/// garde before a flow exists.
///
/// - `business_name`: 2 to 80 characters.
/// - `contact_email`: garde's `email` rule.
/// - `settlement_currency`: garde `length` rule, exactly 3
///   characters (the ISO code shape; settlement itself is
///   USD-only elsewhere in the node and is not decided here).
#[derive(Debug, Clone, PartialEq, Eq, Validate)]
pub struct MerchantSignupInput {
    #[garde(length(min = 2, max = 80))]
    pub business_name: String,
    #[garde(email)]
    pub contact_email: String,
    #[garde(length(min = 3, max = 3))]
    pub settlement_currency: String,
}

/// Where a merchant signup stands. Stages only move forward
/// through [`SignupFlow`]; `Completed` and `Rejected` are final.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignupStage {
    /// Details accepted; waiting for the contact email check.
    EmailVerification,
    /// Email verified; the signup is complete.
    Completed,
    /// The signup was refused; no merchant is created.
    Rejected,
}

/// One merchant signup in flight: the validated input plus its
/// current stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignupFlow {
    input: MerchantSignupInput,
    stage: SignupStage,
}

impl SignupFlow {
    /// Start a signup. The input is garde-validated first; an
    /// invalid signup is refused and no flow exists.
    pub fn start(input: MerchantSignupInput) -> Result<Self, OnboardingError> {
        input.validate()?;
        Ok(Self {
            input,
            stage: SignupStage::EmailVerification,
        })
    }

    /// The current stage of this signup.
    #[must_use]
    pub fn stage(&self) -> SignupStage {
        self.stage
    }

    /// The validated signup details.
    #[must_use]
    pub fn input(&self) -> &MerchantSignupInput {
        &self.input
    }

    /// Record that the contact email check passed. Only legal
    /// from `EmailVerification`; completes the signup.
    pub fn mark_email_verified(&mut self) -> Result<(), OnboardingError> {
        self.advance(SignupStage::EmailVerification, SignupStage::Completed)
    }

    /// Refuse the signup. Legal from any non-final stage; a
    /// completed or already rejected signup cannot be rejected.
    pub fn reject(&mut self) -> Result<(), OnboardingError> {
        self.advance(SignupStage::EmailVerification, SignupStage::Rejected)
    }

    fn advance(&mut self, from: SignupStage, to: SignupStage) -> Result<(), OnboardingError> {
        if self.stage != from {
            return Err(OnboardingError::InvalidTransition {
                stage: self.stage,
                attempted: to,
            });
        }
        self.stage = to;
        Ok(())
    }
}

/// Why a signup or a stage change was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnboardingError {
    /// The signup input failed garde validation.
    InvalidInput(String),
    /// The attempted stage change does not match the current stage.
    InvalidTransition {
        /// Stage the flow is actually in.
        stage: SignupStage,
        /// Stage the caller tried to move to.
        attempted: SignupStage,
    },
}

impl fmt::Display for OnboardingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(report) => {
                write!(f, "invalid merchant signup input: {report}")
            }
            Self::InvalidTransition { stage, attempted } => write!(
                f,
                "merchant signup in stage {stage:?} cannot move to {attempted:?}"
            ),
        }
    }
}

impl std::error::Error for OnboardingError {}

impl From<garde::Report> for OnboardingError {
    fn from(report: garde::Report) -> Self {
        Self::InvalidInput(report.to_string())
    }
}

#[cfg(test)]
mod tests;
