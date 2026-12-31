"""Exercise the trusted Claude workflow without network calls or credentials."""
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import review
from test_review import BASE, FILES, HEAD, LAST, RESULT


class ClaudeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.output = Path(tmp.name) / 'output'
        self.enterContext(patch.dict(os.environ, {
            'GITHUB_EVENT_PATH': f'{tmp.name}/event.json', 'GITHUB_OUTPUT': str(self.output),
            'GITHUB_REPOSITORY': 'owner/repo', 'GITHUB_REF': 'refs/heads/main',
            'GITHUB_ACTOR': 'maintainer', 'GITHUB_TRIGGERING_ACTOR': 'maintainer',
            'GITHUB_RUN_ID': '42', 'GITHUB_RUN_ATTEMPT': '1', 'GITHUB_SERVER_URL': 'https://github.com',
            'PR': '12', 'HEAD': HEAD, 'BASE': BASE, 'REQUESTED': 'false',
            'REVIEW_RESULT': 'success', 'PREPARE_STATE': 'review', 'REVIEW_MODE': 'full',
            'REVIEW_JSON': json.dumps(RESULT),
        }))
        self.enterContext(patch.object(review, 'REVIEWER', 'claude'))
        self.enterContext(patch.object(review, 'api', side_effect=self.api))
        self.actor = {'type': 'User', 'login': 'maintainer'}
        self.run_info = {
            'path': '.github/workflows/claude-review-request.yaml', 'event': 'pull_request',
            'conclusion': 'success', 'actor': self.actor, 'triggering_actor': self.actor,
            'head_repository': {'full_name': 'owner/repo'}, 'head_branch': 'topic', 'head_sha': HEAD,
            'pull_requests': [{'number': 12}],
        }
        self.pr = {'number': 12, 'state': 'open', 'draft': False, 'base': {'sha': BASE},
                   'head': {'ref': 'topic', 'sha': HEAD, 'repo': {'full_name': 'owner/repo'}}}
        self.matches = [self.pr]
        self.files = FILES
        self.reviews = []
        self.posts = []

    def api(self, endpoint, payload=None, pages=False):
        if payload is not None:
            self.posts.append((endpoint, payload))
            return {}
        if endpoint.endswith('/permission'):
            return {'permission': 'write' if '/maintainer/' in endpoint else 'read'}
        if '/pulls?state=open&head=' in endpoint:
            return self.matches
        if endpoint.endswith('/pulls/12'):
            return self.pr
        if '/files?' in endpoint:
            return self.files
        if '/reviews?' in endpoint:
            return self.reviews
        if '/comments?' in endpoint:
            return []
        self.fail(f'Unexpected request to {endpoint}')

    def gate(self, kind='workflow_run', **fields):
        event = {'sender': self.actor, 'repository': {'default_branch': 'main'}, **fields}
        if kind == 'workflow_run':
            event.update(action='completed', workflow_run=self.run_info)
        self.output.write_text('')
        Path(os.environ['GITHUB_EVENT_PATH']).write_text(json.dumps(event))
        with patch.dict(os.environ, GITHUB_EVENT_NAME=kind):
            review.gate()
        return dict(line.split('=', 1) for line in self.output.read_text().splitlines())

    def test_signal_resolves_current_pr(self):
        out = self.gate()
        self.assertEqual((out['ready'], out['requested'], out['pr'], out['head'], out['base']),
                         ('true', 'false', '12', HEAD, BASE))

    def test_missing_association_requires_one_matching_pr(self):
        self.run_info['pull_requests'] = []
        self.matches.clear()
        self.assertNotIn('ready', self.gate())
        self.matches.append(self.pr)
        self.matches.append(dict(self.pr, number=13))
        self.assertNotIn('ready', self.gate())
        self.matches.pop()
        self.assertEqual(self.gate()['ready'], 'true')

    def test_requires_default_branch_and_expected_event(self):
        with patch.dict(os.environ, GITHUB_REF='refs/heads/topic'):
            self.assertNotIn('ready', self.gate('workflow_dispatch', inputs={'pr': '12'}))
        self.assertNotIn('ready', self.gate('pull_request', pull_request={'number': 12}))
        with self.assertRaises(ValueError):
            self.gate('workflow_dispatch', inputs={'pr': '12/commits'})
        self.assertEqual(self.posts, [])

    def test_rejects_untrusted_or_unrelated_runs(self):
        for field, value in [
            ('path', '.github/workflows/build.yaml'), ('event', 'push'), ('conclusion', 'failure'),
            ('actor', {'type': 'Bot', 'login': 'maintainer'}),
            ('actor', {'type': 'User', 'login': 'outsider'}),
            ('triggering_actor', {'type': 'Bot', 'login': 'maintainer'}),
            ('head_repository', {'full_name': 'outsider/fork'}), ('head_sha', LAST),
            ('head_branch', 'other'), ('pull_requests', [{'number': 12}, {'number': 13}]),
        ]:
            with self.subTest(field=field), patch.dict(self.run_info, {field: value}):
                self.assertNotIn('ready', self.gate())
        self.assertEqual(self.posts, [])

    def test_rechecks_live_pr_and_permissions(self):
        for obj, change in [(self.pr, {'state': 'closed'}), (self.pr, {'draft': True}),
                            (self.pr['head'], {'repo': {'full_name': 'outsider/fork'}}),
                            (os.environ, {'GITHUB_TRIGGERING_ACTOR': 'outsider'})]:
            with self.subTest(change=change), patch.dict(obj, change):
                self.assertNotIn('ready', self.gate())
        self.assertEqual(self.posts, [])

    def test_only_explicit_requests_can_review_drafts_and_forks(self):
        self.pr['draft'] = True
        self.pr['head']['repo']['full_name'] = 'outsider/fork'
        issue = {'number': 12, 'pull_request': {'url': 'https://api.github.com/repos/owner/repo/pulls/12'}}
        comment = {'id': 23, 'user': self.actor, 'body': '@claude review'}
        with patch.dict(os.environ, GITHUB_ACTOR='outsider'):
            self.assertNotIn('ready', self.gate('issue_comment', issue=issue, comment=comment))
        for body in ('@claude reviewer', 'please @claude review'):
            with patch.dict(comment, body=body):
                self.assertNotIn('ready', self.gate('issue_comment', issue=issue, comment=comment))
        self.assertEqual(self.gate('issue_comment', issue=issue, comment=comment)['requested'], 'true')
        self.assertEqual(self.gate('workflow_dispatch', inputs={'pr': '12'})['requested'], 'true')
        self.assertEqual(sum(route.endswith('/reactions') for route, _ in self.posts), 1)

    def test_anchored_comment_and_summary_in_one_review(self):
        review.publish()
        posted = [payload for route, payload in self.posts if route.endswith('/reviews')]
        self.assertEqual(len(posted), 1)
        self.assertEqual(posted[0]['event'], 'COMMENT')
        self.assertEqual(posted[0]['commit_id'], HEAD)
        self.assertEqual(posted[0]['comments'][0]['line'], 9)
        self.assertIn(RESULT['summary'], posted[0]['body'])
        self.assertIn(f'<!-- claude-review head={HEAD} base={BASE} -->', posted[0]['body'])

    def test_partial_review_posts_only_valid_findings(self):
        valid = RESULT['findings'][0]
        self.files = FILES + [{'filename': 'large.rs'}]
        result = {'summary': 'Five problems including a rejected claim.', 'findings': [
            dict(valid, body='word ' * 91), valid, dict(valid, path='large.rs'),
            dict(valid, line=999), dict(valid, side='LEFT', severity='high'),
        ]}
        with patch.dict(os.environ, REVIEW_JSON=json.dumps(result)), self.assertRaises(review.IncompleteReview):
            review.publish()
        posted = [payload for route, payload in self.posts if route.endswith('/reviews')]
        self.assertEqual(len(posted), 1)
        self.assertEqual([c['side'] for c in posted[0]['comments']], ['RIGHT', 'LEFT'])
        self.assertIn('Skipped 3 of 5 findings', posted[0]['body'])
        self.assertNotIn(result['summary'], posted[0]['body'])
        self.assertNotIn('large.rs', json.dumps(posted))
        self.assertEqual(self.posts[-1][1]['state'], 'failure')
        self.assertIn('Incomplete review', self.posts[-1][1]['description'])

    def test_partial_review_allows_a_new_run_without_reposting_on_replay(self):
        valid = RESULT['findings'][0]
        result = dict(RESULT, findings=[valid, dict(valid, line=999)])
        with patch.dict(os.environ, REVIEW_JSON=json.dumps(result)), self.assertRaises(review.IncompleteReview):
            review.publish()
        body = next(p['body'] for route, p in self.posts if route.endswith('/reviews'))
        self.reviews = [
            {'user': {'login': review.BOT}, 'body': f'<!-- claude-review head={LAST} base={BASE} -->'},
            {'user': {'login': review.BOT}, 'body': body},
        ]
        self.assertEqual(review.previous_head(self.reviews, BASE), LAST)
        self.posts.clear()
        with patch.dict(os.environ, GITHUB_RUN_ATTEMPT='2'), self.assertRaises(review.IncompleteReview):
            review.publish()
        self.assertEqual([p['state'] for _, p in self.posts], ['failure'])
        with patch.dict(os.environ, GITHUB_RUN_ID='43'):
            review.publish()
        posted = [p for route, p in self.posts if route.endswith('/reviews')]
        self.assertEqual(len(posted), 1)
        self.assertIn(f'<!-- claude-review head={HEAD} base={BASE} -->', posted[0]['body'])
        self.assertEqual(self.posts[-1][1]['state'], 'success')

    def test_no_publication_after_push(self):
        self.pr['head']['sha'] = LAST
        review.publish()
        self.assertTrue(all('/statuses/' in route for route, _ in self.posts))

    def test_no_publication_if_pr_returns_to_draft(self):
        self.pr['draft'] = True
        review.publish()
        self.assertTrue(all('/statuses/' in route for route, _ in self.posts))

    def test_duplicate_run_and_head_are_not_reposted(self):
        for marker in ('run=42', f'head={HEAD} base={BASE}'):
            self.reviews = [{'user': {'login': review.BOT}, 'body': f'<!-- claude-review {marker} -->'}]
            review.publish()
        self.assertTrue(all('/statuses/' in route for route, _ in self.posts))

    def test_missing_or_unanchored_analysis_fails_without_posting(self):
        invalid = dict(RESULT, findings=[dict(RESULT['findings'][0], line=999)])
        for payload in ('', json.dumps(invalid)):
            with patch.dict(os.environ, REVIEW_JSON=payload), self.assertRaises(ValueError):
                review.publish()
            self.assertEqual(self.posts[-1][1]['state'], 'failure')
        self.assertTrue(all('/statuses/' in route for route, _ in self.posts))
