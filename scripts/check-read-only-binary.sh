#!/bin/sh
set -eu

binary=${1:-target/release/avanzarr}

if [ ! -f "$binary" ]; then
  echo "read-only binary not found: $binary" >&2
  exit 1
fi

for operation in \
  placeOrder \
  modifyOrder \
  deleteOrder \
  deleteStopLossOrder \
  placeStopLossOrder \
  modifyStopLossOrder \
  addToWatchlist \
  removeFromWatchlist \
  buyFund \
  sellFund \
  createMonthlySaving \
  pauseMonthlySaving \
  resumeMonthlySaving \
  deleteMonthlySaving \
  createPriceAlert \
  deletePriceAlert
do
  if LC_ALL=C grep -a -F -q "$operation" "$binary"; then
    echo "read-only binary contains mutation operation name: $operation" >&2
    exit 1
  fi
done

echo "read-only binary excludes all 16 mutation operation names"
