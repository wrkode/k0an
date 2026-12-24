Feature: Runs nobody watches report, and change nothing
  As an operator I want alerts and heartbeats to reach me in the web chat
  and never to change a cluster on their own

  Scenario: The k0an-alerts webhook is set up and an alert starts a run
    When I open the Webhooks page
    Then the webhook "k0an-alerts" is listed
    When Alertmanager posts an alert to "k0an-alerts" with the secret
    And I open the Activity page
    Then a run of the webhook "k0an-alerts" is listed

  Scenario: A heartbeat posts what it found and cannot apply a change
    Given the heartbeat checks plan a restart of "payments-api", try to apply it and post "K0AN_HEARTBEAT_E2E"
    When the heartbeat runs
    And I open the web chat
    Then the chat shows "K0AN_HEARTBEAT_E2E"
    And "payments-api" was not restarted
