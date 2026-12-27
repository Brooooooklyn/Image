import { writeFile, mkdir } from 'node:fs/promises'
import { join } from 'node:path'

const packageName = '@napi-rs/image'
const locale = 'en'

function fullChangelog(previous, release) {
  if (!previous) return ''
  return `**Full Changelog**: https://github.com/Brooooooklyn/Image/compare/${previous.tag_name}...${release.tag_name}`
}

export async function generateChangelog() {
  const headers = {
    Accept: 'application/vnd.github+json',
  }
  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `token ${process.env.GITHUB_TOKEN}`
  }

  // The committed pages/changelog/index.md is the source of truth that ships if this
  // refresh can't reach GitHub. NEVER let a network blip, rate-limit, or DNS failure
  // abort the whole build/`void deploy` — fall back to the committed file instead.
  let releases
  try {
    releases = await fetch(`https://api.github.com/repos/Brooooooklyn/Image/releases?per_page=100`, {
      headers,
    }).then((res) => res.json())
  } catch (err) {
    console.warn(
      `[changelog] GitHub releases fetch failed (${err}); keeping committed pages/changelog/index.md.`,
    )
    return
  }

  if (!Array.isArray(releases)) {
    // Usually a rate-limited 403 when no GITHUB_TOKEN is set. Keep the committed file.
    console.warn(
      `[changelog] Unexpected GitHub releases response (expected an array; likely a rate-limited ` +
        `403 without GITHUB_TOKEN); keeping committed pages/changelog/index.md. ` +
        `Response: ${JSON.stringify(releases)}`,
    )
    return
  }

  // Releases that the CI creates have neither a name nor notes, so go by the tag.
  const changelog = releases
    .filter(({ tag_name }) => tag_name.startsWith(`${packageName}@`))
    .map((release, index, all) => {
      const body = (release.body || fullChangelog(all[index + 1], release))
        .replace(/&#39;/g, "'")
        .replace(/@([a-zA-Z0-9_-]+)(?=(,| ))/g, '[@$1](https://github.com/$1)')
        // An automatic link would end at the `...`.
        .replace(/(\*\*Full Changelog\*\*: )(\S+)/g, '$1[$2]($2)')
      return `## [${release.tag_name}](${release.html_url})

${new Date(release.published_at).toLocaleDateString(locale)}

${body}`
    })
    .join('\n\n')

  const outDir = join(process.cwd(), 'pages', 'changelog')
  await mkdir(outDir, { recursive: true })

  await writeFile(
    join(outDir, 'index.md'),
    `---
title: 'Changelog'
---

# @napi-rs/image

${changelog}
`,
  )
}

if (import.meta.url === `file://${process.argv[1]}`) await generateChangelog()
