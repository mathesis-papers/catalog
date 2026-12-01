import Mathlib.NumberTheory.Divisors
import Mathlib.Data.Finset.Powerset

open scoped BigOperators

/-- A set of distinct positive divisors, invariant under d ↦ n / d,
whose sum is twice n. No endpoint membership is imposed. -/
def complementaryDivisorWitness (n : ℕ) : Prop :=
  ∃ s ∈ n.divisors.powerset,
    (∀ d ∈ n.divisors, d ∈ s ↔ n / d ∈ s) ∧
    ∑ d ∈ s, d = 2 * n

def wishpool_target_prop : Prop :=
  ¬ complementaryDivisorWitness 15 ∧ ¬ complementaryDivisorWitness 30
