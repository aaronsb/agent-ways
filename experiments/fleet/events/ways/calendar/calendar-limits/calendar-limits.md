---
description: what the google-workspace calendar tool cannot do, such as RSVP to an invite, set a working location or mark an attendee optional, and the route to take instead
vocabulary: calendar accept decline rsvp invite invitation respond working location office away optional attendee hold travel block occurrence recurring
refire: 0.4
scope: agent
---
# Calendar tool limits

`manage_calendar` creates, edits and deletes events, and it lists and reads them. Some calendar actions it cannot do, so promise them only once a route is chosen.

| Action | What happens | Route |
|---|---|---|
| Accept or decline an invite, or one occurrence | No RSVP operation exists | The Google Calendar web UI through Chrome, or the operator clicks it |
| Change working location (the "Office" all-day entries) | `update` fails with `malformedWorkingLocationEvent` | Same as above |
| Mark an attendee optional | `create` has no flag | Name optional attendees in the description |
| Make an event private, or set its reminder | `create` and `update` have no visibility or reminder parameter, so the calendar's defaults apply | Tell the operator which settings were not applied, and offer the browser route |

When the API cannot do an action, offer to do it in the operator's Chrome, through the conductor, and wait for a yes before starting. Sometimes the operator would rather click RSVPs and working-location changes themselves, so a general go-ahead to arrange a schedule does not cover the browser route.

In the web UI, a working location opens as one entry spanning the whole working week. Narrowing its dates and saving with "Selected dates only" drops the days left out, which then have no working location at all. Afterwards, check the week view, and re-add the original location on any day that lost it, choosing "Selected date only" again.

Do not use `delete` to decline. On an event someone else organizes, it removes the event from the operator's calendar, and what the organizer then sees is unverified. On an event the operator organizes, it cancels the event for every guest.

Before declining, read the event's organizer with `get`. When the operator organizes it, the action is a cancel or a move, which is a different request.

Create holds with `sendUpdates: none` and no attendees. Write `Created by Claude (events role)` in the description so the operator can tell a hold the fleet made from one they made themselves.
