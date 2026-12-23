# GitHub 附件上传与回读

仅在用户明确授权**上传和修改目标 PR 正文**后执行。上传不可撤销；核实 `gh` 当前身份、目标仓库、PR 状态与 head SHA、权限至少 WRITE。不要打印 token、导入 Cookie 或索取凭据。逐张审图脱敏；不要上传日志、个人路径、旧版本或空白图。以下占位符先换成已核对值，使用独立 PowerShell 进程。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = 'OWNER/REPO'; $pr = 123
$file = Get-Item -LiteralPath '.temp/CASE/after.png'
if ($file.Length -gt 10MB -or $file.Length -eq 0) { throw 'Invalid size' }
$meta = gh api "repos/$repo" | ConvertFrom-Json
if (!$meta.permissions.push) { throw 'WRITE required' }
$old = gh pr view $pr --repo $repo --json state,headRefOid,body | ConvertFrom-Json
if ($old.state -ne 'OPEN' -or $old.headRefOid -ne 'EXPECTED_HEAD_SHA') { throw 'Wrong PR/head' }
$name = [uri]::EscapeDataString($file.Name)
$url = gh api --method POST "https://uploads.github.com/user-attachments/assets?name=$name&content_type=image%2Fpng&repository_id=$($meta.id)" -H 'Content-Type: application/octet-stream' -H 'Accept: application/vnd.github+json' --input $file.FullName --jq .url
if ($url -notmatch '^https://github\.com/user-attachments/assets/[0-9a-f-]+$') { throw 'Unexpected attachment URL' }
$url
```

该端点非稳定公开 API，适用于 GitHub.com / 支持的 Enterprise Cloud，不支持 GHES。只对真实 PNG 使用。若返回未知或中断，先核实结果，不重复上传。失败不提交图片、不另建分支、不转第三方图床。

基于 `$old.body` 编辑本轮 `.temp/CASE/body.md`，只替换对应截图区，保留其他内容。用 `![状态及来源](附件URL)` 并注明版本、来源和限制。先引用再回读，孤立附件可能 404。审查正文差异后：

```powershell
$now = gh pr view $pr --repo $repo --json state,headRefOid,body | ConvertFrom-Json
if ($now.state -ne 'OPEN' -or $now.headRefOid -ne $old.headRefOid -or $now.body -cne $old.body) { throw 'PR changed' }
gh pr edit $pr --repo $repo --body-file .temp/CASE/body.md
$saved = gh pr view $pr --repo $repo --json body --jq .body
if (!(($saved -join "`n").Contains("($url)"))) { throw 'Reference missing' }
```

再在已有授权的 GitHub 页面打开该 PR，逐图检查实际加载、图片内容与尺寸，不凭 Markdown、上传返回 URL 或匿名 HEAD 判成功。若所在环境允许通过已有认证客户端下载，核对最终 HTTP 200、`image/png`、文件哈希和读图结果，不把凭据转发给重定向域名。若无法回读，明确写“已引用，远端图片未验证”。更新同一正文，不重复评论。
