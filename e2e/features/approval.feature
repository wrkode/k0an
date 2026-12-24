Feature: A change waits for the person's Apply on a question card
  As an operator I want k0an to show me the plan of a change as a card
  and carry it out only after I choose Apply, so nothing changes without me

  Background:
    Given a new k0an conversation

  Scenario: Apply on the card, then the plan is carried out, once
    When I ask k0an to plan a restart of "payments-api" and ask me
    Then an approval card waits for the plan
    When I choose "Apply" on the card and send it
    Then the conversation shows my answer "Apply" to the plan
    When I ask k0an to carry out the plan
    Then k0an replies "Applied k0an-plan-"
    And "payments-api" was restarted
    When I ask k0an to carry out the plan
    Then k0an replies "has not approved"

  Scenario: Don't apply on the card, and nothing is carried out
    When I ask k0an to plan a restart of "payments-api" and ask me
    Then an approval card waits for the plan
    When I choose "Don't apply" on the card and send it
    And I ask k0an to carry out the plan
    Then k0an replies "has not approved"
    And "payments-api" was not restarted
