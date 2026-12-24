$crates = @('sz-orm-auth','sz-orm-crypto','sz-orm-es','sz-orm-graph','sz-orm-grpc','sz-orm-health','sz-orm-limit','sz-orm-logger','sz-orm-lsp','sz-orm-masking','sz-orm-mqtt','sz-orm-n1-lint','sz-orm-postgis','sz-orm-rw','sz-orm-scheduler','sz-orm-search','sz-orm-sharding','sz-orm-sql-validator','sz-orm-storage','sz-orm-studio','sz-orm-timeseries','sz-orm-tracing','sz-orm-websocket')
foreach ($c in $crates) {
  Write-Output "=== PUBLISH $c $(Get-Date -Format 'HH:mm:ss') ==="
  cargo publish -p $c --all-features --allow-dirty --registry crates-io 2>&1 | Select-Object -Last 4
  if ($LASTEXITCODE -ne 0) { Write-Output "!!! FAILED $c EXIT=$LASTEXITCODE"; break }
}
