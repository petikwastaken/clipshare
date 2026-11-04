# Clipshare — Project Context

## 1. What is Clipshare?

**Clipshare** is an open-source clip and video-sharing platform designed primarily as an alternative to the frustrating limitations of sharing video clips through Discord and similar communication platforms.

The goal is to make sharing clips simple, fast and convenient, without relying on restrictive upload limits, compression or inconvenient external hosting services.

Clipshare should feel familiar to users of Discord in terms of UX patterns, but it is NOT intended to be a visual Discord clone.

**Core concept:** Upload a clip → get a shareable link → send it anywhere.

## 2. Product vision

Clipshare aims to provide:
- Simple video uploading and hosting.
- Convenient sharing through direct links.
- A clean, familiar interface.
- A central place to manage uploaded clips.
- Collections, filtering and clip organization.
- Clear sharing permissions.
- An experience that requires minimal technical knowledge from end users.

The platform should solve an actual everyday problem rather than become an unnecessarily complicated video platform.

## 3. Target audience

Primary audience:
- Discord users.
- Gamers who frequently share gameplay clips.
- Communities that share short videos.
- People who need convenient video hosting and sharing.

Secondary audience:
- Self-hosting enthusiasts.
- Small communities.
- Developers interested in open-source video-sharing infrastructure.

## 4. Technical architecture

The intended architecture separates the frontend, backend and media storage.

| Component | Technology / direction |
|---|---|
| Frontend | Web frontend, currently an HTML-based prototype |
| Backend | Python |
| Database | PostgreSQL (planned architecture) |
| Authentication | Discord OAuth2 |
| Video storage | Backblaze B2 under consideration |
| Frontend hosting | Static hosting |
| Backend hosting | Separate Python application hosting |

Important distinctions:
- The current frontend prototype is not a fully functional application.
- Dashboard, clip cards, upload dialogs, collections, settings and interactions have been prototyped.
- Actual uploads, persistent data, statistics and sharing still need backend integration.
- Discord OAuth2 is the intended authentication method.
- Backblaze B2 is being evaluated for scalable object storage.

Do not assume every planned component is already implemented.

## 5. Current product / UI direction

The frontend prototype includes:
- Dashboard.
- Clip cards.
- Upload interface.
- Share dialogs.
- Settings.
- Collections.
- Filtering.
- Copy-link interactions.
- Brand Lab.

Important UX flow:

**Upload → Upload completion confirmation → Copy share link → Share.**

The user should always understand:
- Whether an upload succeeded.
- Where their clip is stored.
- Who can access it.
- How to share it.

## 6. Visual identity

Current branding direction:

- Primary color: #6A3EFF
- Accent color: #F2EA00
- Dark neutral surfaces.
- Clean, modern interface.
- Onest Medium for the wordmark and UI.
- IBM Plex Mono for technical metadata.

Logo concept:
- Metaball-inspired sharing symbol.
- Reversible C-like shape.
- Yellow circle representing unified content.

The identity should be recognizable and consistent, not overloaded with unnecessary visual effects.

## 7. Business and infrastructure considerations

Clipshare is intended to be open source.

However, open source does not automatically mean free infrastructure.

Important considerations:
- Object storage costs.
- Bandwidth and download costs.
- Backend hosting.
- Database hosting.
- Static frontend hosting.
- Storage growth over time.
- Scalability and operational maintenance.

Backblaze B2 is currently being evaluated against purchasing and maintaining physical storage.

A previous cost model used:
- Initial storage volume: 1 TB.
- Estimated volume after 24 months: 2.46 TB.
- Estimated disk capacity exhaustion: approximately 16.4 months.
- Estimated Backblaze B2 cost over 24 months: approximately 6,639 CZK.

These are model assumptions, not guaranteed real-world costs.

One of the major strategic questions is how to make Clipshare accessible to people who want to use it without requiring everyone to deploy and maintain their own complete infrastructure.

Potential hosted-service and self-hosted distribution models need to be evaluated separately.

## 8. Priorities

When suggesting features, architecture or improvements, prioritize:

1. **Core functionality** — reliable uploading, storage, playback and sharing.
2. **User experience** — make sharing significantly easier than existing alternatives.
3. **Reliability** — uploads must work consistently, and links must remain accessible.
4. **Cost efficiency** — storage and bandwidth costs must be sustainable.
5. **Security** — authentication, authorization, upload validation and access control.
6. **Scalability** — architecture should handle increasing storage and user numbers.
7. **Maintainability** — avoid unnecessary complexity and difficult infrastructure.
8. **Adoption** — make Clipshare easy to discover, understand and start using.

## 9. Constraints and things to avoid

- Do not turn Clipshare into a complicated social network.
- Do not introduce features just because competing platforms have them.
- Do not overengineer the initial version.
- Do not assume unlimited storage or bandwidth.
- Do not ignore operational costs.
- Do not confuse a frontend prototype with a production-ready implementation.
- Do not recommend expensive infrastructure without explaining why it is necessary.
- Do not blindly recommend microservices when a simpler architecture would work.
- Do not prioritize marketing gimmicks over actual product value.

Prefer practical, cost-conscious solutions that can be implemented and maintained by a small development effort.

## 10. How to assist with this project

Act as a combination of:
- Software architect.
- Full-stack development advisor.
- Product strategist.
- UX reviewer.
- Infrastructure and cost analyst.
- Open-source project advisor.

When answering:
- Explain technical decisions and their trade-offs.
- Distinguish between implemented, planned and hypothetical features.
- Give concrete examples and implementation suggestions.
- Consider both development complexity and long-term operational costs.
- Challenge questionable assumptions instead of automatically agreeing.
- Prefer actionable recommendations over generic startup advice.

The goal is to help build a genuinely useful, sustainable and technically sound open-source video-sharing platform.

**Important:** Treat this document as project context, not as a complete technical specification. Ask for source code, schemas or current implementation details when necessary rather than inventing them.