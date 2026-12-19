import { cssr } from '../utils/cssr'

export const GLOBAL_STYLE_ID = 'dsh-tauri-ui-global-styles'

export const EXTERNAL_LINK_MENU_ICON_SELECTOR = '[data-context-menu] [class$="viewport"]:has(> [class$="itemWrap"]:nth-child(1) > button > [class$="itemIcon"]:not(:empty)):has(> [class$="itemWrap"]:nth-child(2) > button > [class$="itemIcon"]:empty):has(> [class$="itemWrap"]:nth-child(3) > button > [class$="itemIcon"]:not(:empty)) > [class$="itemWrap"]:nth-child(2) > button > [class$="itemIcon"]:empty'

const EXTERNAL_LINK_ICON = 'url("data:image/svg+xml,%3Csvg xmlns=\'http://www.w3.org/2000/svg\' viewBox=\'0 0 16 16\' fill=\'none\' stroke-width=\'1\'%3E%3Cpath d=\'M11.7256 2.77441C12.5538 2.77469 13.2256 3.44616 13.2256 4.27441V10.1416H12.2256V4.27441C12.2256 3.99844 12.0015 3.77469 11.7256 3.77441H5.7207V2.77441H11.7256Z\' fill=\'black\'/%3E%3Cpath vector-effect=\'non-scaling-stroke\' d=\'M2.77441 13.2255L12.3756 3.62427\' stroke=\'black\'/%3E%3C/svg%3E")'

const { c } = cssr

export default c([
  c('[data-slot="sidebar.right.tab.guide"]', [
    c('[class$="guide"]', {
      gap: '8px',
    }),
    c('[class$="entry"]', {
      border: 'none',
      padding: '8px 16px',
      gap: '12px',
      minHeight: 'auto',
      alignItems: 'start',
    }),
    c('[class$="entry"]>button', {
      border: 'none',
      padding: '8px 16px',
      gap: '12px',
      minHeight: 'auto',
      alignItems: 'start',
    }),
    c('[class$="entryIcon"], [class$="icon"]', {
      marginTop: '2px',
      width: '18px',
      height: '18px',
    }),
    c('[class$="entryTitle"], [class$="title"]', {
      fontSize: '14px',
    }),
    c('[class$="entryDescription"], [class$="description"]', {
      fontSize: '12px',
    }),
  ]),
  c('[data-dsh-dock-fallback]', {
    display: 'none !important',
  }),
  c(EXTERNAL_LINK_MENU_ICON_SELECTOR, [
    c('&::before', {
      content: '""',
      display: 'block',
      width: '14px',
      height: '14px',
      backgroundColor: 'currentColor',
      WebkitMaskImage: EXTERNAL_LINK_ICON,
      WebkitMaskRepeat: 'no-repeat',
      WebkitMaskPosition: 'center',
      WebkitMaskSize: '14px 14px',
      maskImage: EXTERNAL_LINK_ICON,
      maskRepeat: 'no-repeat',
      maskPosition: 'center',
      maskSize: '14px 14px',
    }),
  ]),
  c('[data-dsh-toggle-cluster], .nArs4W_toggleCluster', {
    top: '6px !important',
    right: '6px !important',
    gap: '2px !important',
  }),
  c('[data-dsh-toggle-cluster] button[aria-label], .nArs4W_toggleCluster button[aria-label]', {
    display: 'flex !important',
    borderRadius: '8px !important',
    flexShrink: 0,
  }),
  c('[class$="_panelRow"], [class*="_panelRow "]', {
    color: 'var(--dsw-alias-label-primary) !important',
  }),
  c('[class$="logoRow"]', {
    color: 'var(--dsw-alias-label-primary) !important',
    justifyContent: 'center !important',
  }, [
    c('[class$="brand"], [class*="brand "]', {
      justifyContent: 'center !important',
    }),
  ]),
  c('[class*="collapsed"] [class$="logoRow"]', {
    justifyContent: 'flex-start !important',
  }),
  c('.triggerRow', {
    position: 'relative',
    flex: 'none',
    display: 'flex',
    alignItems: 'center',
    gap: '8px',
    width: '100%',
    margin: '4px 0',
  }),
  c('.triggerRow.railRow', {
    width: '36px',
    margin: '8px 0 10px',
  }),
  c('[data-slot-sidebar="dsh-tauri-ui"]', [
    c('[data-slot="settings.section"] > [data-slot-item] > :is(div, section, main, article, form)', {
      boxSizing: 'border-box',
      width: '100% !important',
      maxWidth: 'none !important',
    }),
  ]),
  c('[data-slot="conversation.chat.turnTail"]', [
    c('[class$="card"]', {
      borderRadius: '14px !important',
    }),
    c('[class$="toggle"]', {
      borderTop: '.5px solid var(--dsw-alias-border-l2)',
    }),
    c('[class$="statCounts"]', {
      fontSize: '12px',
    }),
    c('[class$="title"]', {
      fontWeight: '550',
    }),
    c('[class$="tile"]', {
      border: 'none',
      background: 'var(--dsw-alias-interactive-bg-hover, rgba(127,127,127,0.08))',
    }),
    c('[class$="tileMark"]', {
      background: 'var(--dsw-alias-label-primary)',
    }),
  ]),
  c(':where([data-chat-flow] > [data-chat-anchor-key]:not([hidden]))', {
    contentVisibility: 'auto',
    containIntrinsicSize: 'auto 320px',
  }),
  c('[data-chat-flow] > [data-chat-anchor-key]:not([hidden])', {
    paddingLeft: '24px',
    marginLeft: '-24px',
  }),

  c('[class$="sidebarCol"]', {
    borderRight: 'none !important',
  }),
  c('[class$="centerCol"]', {
    background: 'var(--dsw-alias-bg-base)',
    borderRadius: '16px 0 0 0',
    cornerShape: 'round',
  }),
  c('[data-slot="root"] > div', {
    background: 'var(--dsw-specific-sidebar-fill)',
  }),
])
