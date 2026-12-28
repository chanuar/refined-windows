const GITLAB_COM: &str = "gitlab.com";
const SIGNED_IN: &str = "Logged in to ";
const DID_NOT_ANSWER: &str = "API call failed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub host: String,
    pub username: String,
    /// Another site, which goes first, did not answer.
    pub(super) is_second_choice: bool,
}

/// The account of the GitLab of a company goes first: whoever has one rarely wants the public site.
pub(super) fn account_in_use(printed: &str) -> Option<Account> {
    let printed = without_colors(printed);
    let accounts = || printed.lines().filter_map(account_in);
    accounts()
        .find(|account| account.host != GITLAB_COM)
        .or_else(|| {
            Some(Account {
                is_second_choice: printed.contains(DID_NOT_ANSWER),
                ..accounts().next()?
            })
        })
}

fn account_in(line: &str) -> Option<Account> {
    let (_, signed_in) = line.split_once(SIGNED_IN)?;
    let mut words = signed_in.split_whitespace();
    let host = words.next()?;
    let username = words.nth(1)?;
    Some(Account {
        host: host.to_owned(),
        username: username.to_owned(),
        is_second_choice: false,
    })
}

fn without_colors(text: &str) -> String {
    let mut parts = text.split('\u{1b}');
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        plain.push_str(part.split_once('m').map_or("", |(_, rest)| rest));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_SITES: &str = "gitlab.com
  ✓ Logged in to gitlab.com as ana-public (C:\\glab-cli\\config.yml)
  ✓ Token found: **************************
gitlab.example.com
  ✓ Logged in to gitlab.example.com as ana.sample (keyring)
";

    fn account(host: &str, username: &str) -> Account {
        Account {
            host: host.to_owned(),
            username: username.to_owned(),
            is_second_choice: false,
        }
    }

    #[test]
    fn the_site_of_a_company_is_preferred() {
        assert_eq!(
            account_in_use(TWO_SITES),
            Some(account("gitlab.example.com", "ana.sample"))
        );
    }

    #[test]
    fn the_public_site_is_used_when_it_is_the_only_one_that_answers() {
        let printed = "gitlab.com
  ✓ Logged in to gitlab.com as ana-public (GITLAB_TOKEN)
gitlab.example.com
  x gitlab.example.com: API call failed: dial tcp: no such host
";
        assert_eq!(
            account_in_use(printed),
            Some(Account {
                is_second_choice: true,
                ..account("gitlab.com", "ana-public")
            })
        );
    }

    #[test]
    fn colors_are_ignored() {
        let printed = "  \u{1b}[32m✓\u{1b}[0m Logged in to gitlab.example.com as \u{1b}[0;1;39mana\u{1b}[0m (keyring)";
        assert_eq!(
            account_in_use(printed),
            Some(account("gitlab.example.com", "ana"))
        );
    }

    #[test]
    fn nobody_is_signed_in_without_that_line() {
        assert_eq!(
            account_in_use("No GitLab instance has been authenticated"),
            None
        );
    }
}
