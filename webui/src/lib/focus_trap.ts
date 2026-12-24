const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (el) => !el.hasAttribute('disabled') && el.getAttribute('aria-hidden') !== 'true' && el.offsetParent !== null,
  );
}

export function focusTrap(node: HTMLElement): { destroy: () => void } {
  const previousActive = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  let restored = false;

  const raf = requestAnimationFrame(() => {
    const auto = node.querySelector<HTMLElement>('[data-autofocus]');
    if (auto && !auto.hasAttribute('disabled')) {
      auto.focus();
      return;
    }
    const items = getFocusableElements(node);
    if (items.length > 0) {
      if (!node.contains(document.activeElement)) {
        items[0].focus();
      }
      return;
    }
    if (!node.hasAttribute('tabindex')) {
      node.setAttribute('tabindex', '-1');
    }
    node.focus();
  });

  function onKeyDown(e: KeyboardEvent) {
    if (e.key !== 'Tab') return;
    const items = getFocusableElements(node);
    if (items.length === 0) {
      e.preventDefault();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement as HTMLElement | null;

    if (e.shiftKey) {
      if (!active || active === first || !node.contains(active)) {
        e.preventDefault();
        last.focus();
      }
    } else if (!active || active === last || !node.contains(active)) {
      e.preventDefault();
      first.focus();
    }
  }

  node.addEventListener('keydown', onKeyDown);

  return {
    destroy() {
      cancelAnimationFrame(raf);
      node.removeEventListener('keydown', onKeyDown);
      if (!restored && previousActive && document.contains(previousActive)) {
        restored = true;
        requestAnimationFrame(() => {
          previousActive.focus();
        });
      }
    },
  };
}
