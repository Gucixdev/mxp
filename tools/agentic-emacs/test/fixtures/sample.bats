#!/usr/bin/env bats
# fixture for aemacs tests: one test passes, one fails on purpose

@test "addition works" {
  [ $((1 + 1)) -eq 2 ]
}

@test "this one fails on purpose" {
  [ $((1 + 1)) -eq 3 ]
}
