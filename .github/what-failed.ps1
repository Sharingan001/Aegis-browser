# Shows on the page of the run what failed. That can be read without signing in.
$found = Select-String log.txt -Pattern '^error|error( [A-Z]+\d+)?:|FAILED|panicked|running for over|result:' -Context 1,4 | Select-Object -First 12 | Out-String -Width 400
if ($found.Length -gt 3500) { $found = $found.Substring(0, 3500) }
echo "::error::$($found -replace '%', '%25' -replace '\r?\n', '%0A')"
