- **Integrations.** Preferences has an Integrations page: add GitHub, Hugging Face, 1Password or
  any MCP server at an address, and your Rivets on the server can use it. Keys you give are kept
  encrypted with `BURROW_BUBBLE_SECRET_KEY`, which the server's owner sets, and no Rivet sees them.
  Integrations you sign in to, such as Google Calendar, are still added on a computer. Without
  that key the server still starts, and says integration keys are off; if it changes, the page
  says the saved keys can't be opened, with Forget Old Keys to add them again.
- **Allow a change from any device.** When a Rivet on the server wants to change something through
  an integration, the chat shows Allow, Allow for This Chat and Don't Allow, on your phone too.
