Feature: The Fleet page shows what is wrong
  As an operator I want one page with every problem k0an found,
  so I can see the fleet's state without asking

  Scenario: A check fills the page, and Check now asks for another
    Given k0an has checked the lab
    When I open the Fleet page from the sidebar
    # inventory-web's image never pulls; the approval scenario restarts
    # payments-api, so that one may be between crashes.
    Then the Fleet page lists "inventory-web"
    And the Fleet page shows "Last check"
    When I press "Check now" on the Fleet page
    Then the Fleet page says "Check requested"
