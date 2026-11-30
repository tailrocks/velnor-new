n=$1
for id in $(gh api graphql -f query='query($n:Int!){repository(owner:"tailrocks",name:"velnor-new"){pullRequest(number:$n){reviewThreads(first:50){nodes{id isResolved}}}}}' -F n=$n --jq '.data.repository.pullRequest.reviewThreads.nodes[] | select(.isResolved|not) | .id'); do
 gh api graphql -f query='mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){thread{isResolved}}}' -f id=$id --jq .data.resolveReviewThread.thread.isResolved
done
