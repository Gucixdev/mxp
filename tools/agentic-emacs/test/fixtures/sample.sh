#!/usr/bin/env bash
# fixture for aemacs tests: shellcheck finds 2 things here
name=$1
files=$(ls *.txt)
for f in $files; do
  echo $f
done
greet() {
  echo "hello $name"
}
if true;then
greet
fi
